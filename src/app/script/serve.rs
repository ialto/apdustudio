// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The run's requests: commands, reconnections, notes, questions and permissions.

use super::*;

impl ApduStudio {
    pub(super) fn serve_js(&mut self, r: &mut JsRun, req: Request) {
        match req {
            Request::Params {
                meta,
                fields,
                reply,
            } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let (mut all, mut texts) = match self.reader_fields(&meta.readers, &values) {
                    Ok(f) => f,
                    Err(why) => {
                        let _ = reply.send(Err(why));
                        return;
                    }
                };
                if let Some(js) = self.js.as_mut() {
                    js.meta = meta;
                }
                texts.extend(fields.iter().map(|f| first_text(f, &values)));
                all.extend(fields);
                let fields = all;
                if fields.is_empty() {
                    let _ = reply.send(Ok(Vec::new()));
                    return;
                }
                let name = self
                    .js
                    .as_ref()
                    .and_then(|j| j.path.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.dialogs.push_back(Dialog::form(
                    format!("Run {name}"),
                    fields,
                    texts,
                    FormReply::Params(reply),
                ));
                r.waiting = true;
            }
            Request::Readers { aliases, reply } => self.js_readers(r, aliases, reply),
            Request::Begin(at) => {
                self.with_session(r, |s, _| s.begin(at));
            }
            Request::Send { cmd, reply } => self.js_send(r, cmd, reply),
            Request::Decoded {
                number,
                source,
                tree,
            } => {
                self.with_session(r, |s, log| s.decoded(None, &source, &tree, log));
                let at = (number as usize).checked_sub(1);
                if let Some(id) = at.and_then(|i| r.ids.get(i)) {
                    self.transcript.add_decoded(
                        *id,
                        Decoded {
                            by: SCRIPT.into(),
                            source,
                            tree,
                        },
                    );
                }
            }
            Request::Amend {
                number,
                expected,
                reply,
            } => {
                let amended = self
                    .with_session(r, |s, log| s.amend(number, &expected, log))
                    .unwrap_or_else(|| Err("the run is over".into()));
                let answer = amended.map(|(why, _)| {
                    let at = (number as usize).checked_sub(1);
                    if let Some(id) = at.and_then(|i| r.ids.get(i)) {
                        let v = match &why {
                            Some(w) => Verdict::Failed(w.clone()),
                            None => Verdict::Passed,
                        };
                        self.transcript.set_verdict(*id, v);
                    }
                    why
                });
                let _ = reply.send(answer);
            }
            Request::Reader { alias, reply } if r.is_first(alias.as_deref()) => {
                let answer = match (&self.card_info, self.card_open) {
                    (Some(c), true) => Ok(ReaderInfo {
                        name: self.reader_name(),
                        atr: c.atr.clone(),
                        contactless: c.contactless.clone(),
                    }),
                    _ => Err(card::NO_CONNECTION.to_string()),
                };
                let _ = reply.send(answer);
            }
            Request::Reader { alias, reply } => {
                r.waiting = true;
                self.worker.call(
                    move |d| {
                        let Devices { card, readers, .. } = d;
                        let rd = readers.as_mut().ok_or(NO_RUN)?;
                        rd.info(card, alias.as_deref())
                    },
                    move |app: &mut ApduStudio, answer| {
                        if let Some(r) = app.js_run.as_mut() {
                            r.waiting = false;
                        }
                        let _ = reply.send(answer.map_err(|e| e.to_string()).and_then(|a| a));
                    },
                );
            }
            Request::Reconnect { alias, how, reply } => self.js_reconnect(r, alias, how, reply),
            Request::Disconnect {
                alias,
                disposition,
                reply,
            } => self.js_disconnect(r, alias, disposition, reply),
            Request::Step(text) => {
                self.with_session(r, |s, _| s.step(&text));
                self.transcript.note(Level::Info, format!("Step: {text}"));
                self.status = format!("Running: {text}");
                if let Some(js) = self.js.as_mut() {
                    js.steps.push(text);
                }
            }
            Request::Note(note, text) => {
                self.with_session(r, |s, log| s.note(note, &text, log));
                let level = match note {
                    Note::Warn => Level::Warning,
                    Note::Error => Level::Error,
                    _ => Level::Info,
                };
                self.transcript.note(level, text);
            }
            Request::Check { passed, text } => {
                self.with_session(r, |s, log| s.check(passed, &text, log));
                if passed {
                    self.transcript
                        .note(Level::Info, format!("Check passed: {text}"));
                } else {
                    self.transcript
                        .note(Level::Error, format!("Check failed: {text}"));
                }
            }
            Request::Ask { field, reply } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let text = first_text(&field, &values);
                self.dialogs.push_back(Dialog::form(
                    "The script asks".into(),
                    vec![field],
                    vec![text],
                    FormReply::Ask(reply),
                ));
                r.waiting = true;
            }
            Request::Form {
                title,
                fields,
                reply,
            } => {
                let values = self
                    .js
                    .as_ref()
                    .map(|j| j.values.clone())
                    .unwrap_or_default();
                let texts = fields.iter().map(|f| first_text(f, &values)).collect();
                let title = if title.is_empty() {
                    "The script asks".to_string()
                } else {
                    title
                };
                self.dialogs
                    .push_back(Dialog::form(title, fields, texts, FormReply::Form(reply)));
                r.waiting = true;
            }
            Request::Show { title, view } => {
                self.with_session(r, |s, log| s.show(&title, &view, log));
                let title = if title.is_empty() {
                    view.kind().to_string()
                } else {
                    title
                };
                // The detail follows the run when it shows nothing or its last entry.
                let follow = self.transcript.selected.is_none()
                    || self.transcript.selected == self.transcript.last_id();
                let id = match view {
                    // Text reads in the list: nothing more for the detail.
                    View::Text(t) => {
                        self.transcript
                            .note(Level::Info, format!("{title}\n{}", t.trim_end()));
                        None
                    }
                    v => Some(self.transcript.note_view(title, v)),
                };
                if follow && id.is_some() {
                    self.transcript.selected = id;
                }
            }
            Request::Allow { write, path, reply } => {
                let known = self
                    .js
                    .as_ref()
                    .is_some_and(|j| j.granted.iter().any(|(w, p)| *w == write && *p == path));
                if known {
                    let _ = reply.send(true);
                } else {
                    self.dialogs.push_back(Dialog::Allow { write, path, reply });
                    r.waiting = true;
                }
            }
            Request::Progress { done, total, text } => {
                self.status = if text.is_empty() {
                    format!("Running: {done} of {total}")
                } else {
                    format!("Running: {text} ({done} of {total})")
                };
                if let Some(js) = self.js.as_mut() {
                    js.progress = Some((done, total, text));
                }
            }
            Request::IterationDone { reply } => {
                r.ids.clear();
                let (more, status) = self
                    .with_session(r, |s, log| s.iteration_done(log))
                    .unwrap_or((false, String::new()));
                if more {
                    self.transcript.note(Level::Info, status.clone());
                    self.status = status;
                    if let Some(js) = self.js.as_mut() {
                        js.steps.clear();
                    }
                }
                let _ = reply.send(more);
            }
            Request::Evaluated(_) | Request::Finished(_) => {}
        }
    }

    /// A line of the run's report, written to the log too.
    pub(super) fn js_note(&mut self, text: &str) {
        if let Some(mut r) = self.js_run.take() {
            self.with_session(&mut r, |s, log| s.note(Note::Info, text, log));
            self.js_run = Some(r);
        }
    }

    /// Connects a reader of the script again (`reconnect()`).
    pub(super) fn js_reconnect(
        &mut self,
        r: &mut JsRun,
        alias: Option<String>,
        how: Reconnect,
        reply: Sender<Result<ReaderInfo, String>>,
    ) {
        let first = r.is_first(alias.as_deref());
        r.waiting = true;
        self.worker.call(
            move |d| {
                let Devices {
                    system,
                    card,
                    readers,
                    ..
                } = d;
                let system = system.as_mut().ok_or(card::NO_CONNECTION)?;
                let rd = readers.as_mut().ok_or(NO_RUN)?;
                let info = rd.reconnect(system.as_mut(), card, alias.as_deref(), how)?;
                let protocol = card::protocol_name(
                    card.as_ref()
                        .and_then(|c| c.status().ok())
                        .and_then(|s| s.protocol),
                );
                Ok((info, rd.label(alias.as_deref()), rd.first.clone(), protocol))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok((info, label, conn, protocol)) => {
                        let text = readers::reconnected_text(&label, how.disposition, &info);
                        app.js_note(&text);
                        let reset = how.disposition != Disp::Leave;
                        // A reset may count as a card out and in: the watch starts again.
                        app.forget_events();
                        if first {
                            app.card_open = true;
                            app.card_removed = false;
                            app.phone_away = None;
                            app.card_info = Some(crate::app::CardInfo {
                                share: conn.share,
                                proto: conn.proto,
                                protocol,
                                atr: info.atr.clone(),
                                contactless: info.contactless.clone(),
                            });
                            if reset {
                                app.transcript
                                    .note_connected(text, &info.name, info.atr.clone());
                            } else {
                                app.transcript.note(Level::Info, text);
                            }
                        } else if reset {
                            app.transcript.note_other_readers(
                                text,
                                vec![(info.name.clone(), info.atr.clone())],
                            );
                        } else {
                            app.transcript.note(Level::Info, text);
                        }
                        let _ = reply.send(Ok(info));
                    }
                    Err(e) => drop(reply.send(Err(e))),
                }
                if let Some(r) = app.js_run.as_mut() {
                    r.waiting = false;
                }
            },
        );
    }

    /// Disconnects a reader of the script (`disconnect()`).
    pub(super) fn js_disconnect(
        &mut self,
        r: &mut JsRun,
        alias: Option<String>,
        disposition: Disp,
        reply: Sender<Result<(), String>>,
    ) {
        let first = r.is_first(alias.as_deref());
        r.waiting = true;
        self.worker.call(
            move |d| {
                let Devices { card, readers, .. } = d;
                let rd = readers.as_mut().ok_or(NO_RUN)?;
                rd.disconnect(card, alias.as_deref(), disposition)?;
                Ok(rd.label(alias.as_deref()))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok(label) => {
                        let text = readers::disconnected_text(&label, disposition);
                        app.js_note(&text);
                        app.transcript.note(Level::Info, text);
                        if first {
                            app.closed();
                        }
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => drop(reply.send(Err(e))),
                }
                if let Some(r) = app.js_run.as_mut() {
                    r.waiting = false;
                }
            },
        );
    }

    /// Sends a command of the script on the reader thread, to the reader of its alias.
    pub(super) fn js_send(
        &mut self,
        r: &mut JsRun,
        cmd: Outgoing,
        reply: Sender<Result<Exchange, String>>,
    ) {
        let Some(mut session) = r.session.take() else {
            let _ = reply.send(Err("the run is over".into()));
            return;
        };
        r.waiting = true;
        // A look at the reader before the command, when one is due, as between a `.apdu`
        // run's commands: a card taken out is told where it happened.
        self.watch_reader();
        self.worker.call(
            move |d| {
                let mut lines: Vec<String> = Vec::new();
                let alias = cmd.reader.as_deref();
                let Devices { card, readers, .. } = d;
                let sent = match readers.as_mut() {
                    Some(rd) => rd
                        .name(alias)
                        .and_then(|name| Ok((rd.link(card, alias)?, name))),
                    None => Ok((card.as_deref_mut().map(|c| c as _), String::new())),
                };
                let sent = sent.map(|(link, name)| {
                    let (ex, done) = session.send(&cmd, link, &mut |l| lines.push(l.to_string()));
                    (ex, done, name)
                });
                // Written as it comes (`lines`): not kept whole.
                session.forget_report();
                (session, sent, lines, cmd)
            },
            move |app: &mut ApduStudio, answer| {
                let Some(r) = app.js_run.as_mut() else {
                    return;
                };
                r.waiting = false;
                match answer {
                    Ok((session, Err(e), _, _)) => {
                        r.session = Some(session);
                        let _ = reply.send(Err(e));
                    }
                    Ok((session, Ok((ex, done, name)), lines, cmd)) => {
                        app.write_log_lines(&lines);
                        let id = app.record_js(&done);
                        if let Some(p) = cmd.plain {
                            app.transcript.set_plain(id, p);
                        }
                        if let Some(alias) = cmd.reader {
                            app.transcript.set_via(
                                id,
                                Via {
                                    alias,
                                    reader: name,
                                },
                            );
                        }
                        if let Some(r) = app.js_run.as_mut() {
                            r.session = Some(session);
                            r.ids.push(id);
                        }
                        let _ = reply.send(Ok(ex));
                    }
                    Err(e) => {
                        // The run's accounts were lost with the reader thread's job.
                        r.handle.stop();
                        let _ = reply.send(Err(e.to_string()));
                    }
                }
            },
        );
    }

    /// A form's answer: the script's parameters, or the answer to its question.
    pub(in crate::app) fn form_answered(
        &mut self,
        fields: Vec<Field>,
        texts: Vec<String>,
        reply: FormReply,
        ok: bool,
    ) {
        if let Some(r) = self.js_run.as_mut() {
            r.waiting = false;
        }
        if !ok {
            match reply {
                FormReply::Params(tx) => drop(tx.send(Err("the parameters were cancelled".into()))),
                // A question cancelled stops the run.
                FormReply::Ask(_) | FormReply::Form(_) => self.stop_requested = true,
            }
            return;
        }
        let mut values = Vec::new();
        let mut chosen = Vec::new();
        for (f, t) in fields.iter().zip(&texts) {
            if let Some(js) = self.js.as_mut() {
                js.values.insert(f.name.clone(), t.clone());
            }
            if let Some(alias) = f.name.strip_prefix(READER_FIELD) {
                chosen.push((alias.to_string(), t.clone()));
                continue;
            }
            match f.parse(t) {
                Ok(v) => values.push(v),
                Err(e) => values.push(Value::Text(e)),
            }
        }
        if !chosen.is_empty() {
            // The first is the connected card: nothing to remember.
            self.remember_readers(&chosen[1..]);
            if let Some(r) = self.js_run.as_mut() {
                r.chosen = chosen.into_iter().skip(1).map(|(_, t)| t).collect();
            }
        }
        match reply {
            FormReply::Params(tx) | FormReply::Form(tx) => drop(tx.send(Ok(values))),
            FormReply::Ask(tx) => {
                drop(tx.send(values.pop().ok_or_else(|| "no answer".to_string())))
            }
        }
    }

    /// The person's answer to a script reading or writing outside its folders.
    pub(in crate::app) fn allow_answered(
        &mut self,
        write: bool,
        path: PathBuf,
        reply: Sender<bool>,
        ok: bool,
    ) {
        if let Some(r) = self.js_run.as_mut() {
            r.waiting = false;
        }
        if ok {
            if let Some(js) = self.js.as_mut() {
                js.granted.push((write, path));
            }
        }
        let _ = reply.send(ok);
    }
}
