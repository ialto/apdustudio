// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The terminal as a JavaScript script's host: its questions, report and files.

use super::*;

/// Serves a JavaScript script's requests in the terminal.
pub(super) struct Terminal<'a, 'i> {
    pub(super) args: &'a RunArgs,
    pub(super) session: Session,
    pub(super) system: Box<dyn CardSystem>,
    /// The connected card's link; None once the script disconnected it.
    pub(super) link: Option<Box<dyn CardLink>>,
    pub(super) readers: Readers,
    /// Which `--param`s were used.
    pub(super) used: Vec<bool>,
    pub(super) input: Option<&'a mut (dyn BufRead + 'i)>,
    pub(super) out: &'a mut dyn Write,
    pub(super) err: &'a mut dyn Write,
    pub(super) journal: Option<Journal>,
    /// How much of the report is printed.
    pub(super) printed: usize,
    pub(super) iteration: u32,
    /// The current step, for the JSON lines.
    pub(super) step: String,
    pub(super) decoding: Option<Decoding>,
    /// Refuses the commands an agent may not send (`mcp`), saying why.
    pub(super) guard: Option<&'a Guard<'a>>,
}

/// Says why a command may not go (`mcp`'s reading commands); `to` says where it goes, asked
/// only for a command that doesn't read.
pub(super) type Guard<'a> =
    dyn Fn(&Outgoing, &mut dyn FnMut() -> Option<mcp::Destination>) -> Result<(), String> + 'a;

/// Writes to the log, if there is one.
pub(super) fn logger(journal: &mut Option<Journal>) -> impl FnMut(&str) + '_ {
    move |t: &str| {
        if let Some(j) = journal.as_mut() {
            let _ = j.write(t);
        }
    }
}

impl Terminal<'_, '_> {
    /// Prints the report's new lines (not with `--json`).
    pub(super) fn flush(&mut self) {
        if !self.args.json {
            let report = self.session.report();
            let _ = write!(
                self.out,
                "{}",
                report.get(self.printed..).unwrap_or_default()
            );
            self.printed = report.len();
        }
    }

    /// A JSON line (with `--json`).
    pub(super) fn line(&mut self, fields: &[(&str, J)]) {
        if self.args.json {
            let _ = writeln!(self.out, "{}", json(fields));
        }
    }

    /// The `--param` given for `name`, if any.
    pub(super) fn given(&mut self, name: &str) -> Option<String> {
        // The last one given wins; those before it are used too.
        let i = self.args.params.iter().rposition(|(n, _)| n == name)?;
        for (j, (n, _)) in self.args.params.iter().enumerate() {
            if n == name {
                self.used[j] = true;
            }
        }
        Some(self.args.params[i].1.clone())
    }

    /// Asks `f` in the terminal until a valid answer comes.
    pub(super) fn question(&mut self, f: &Field) -> Result<Value, String> {
        let Some(input) = self.input.as_mut() else {
            return Err("no terminal to ask".into());
        };
        loop {
            let default = f
                .default
                .as_deref()
                .map(|d| format!(" [{d}]"))
                .unwrap_or_default();
            let _ = write!(self.err, "{} ({}){default}: ", f.label, f.hint());
            let _ = self.err.flush();
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => return Err(format!("no answer to \"{}\"", f.label)),
                Ok(_) => {}
            }
            let typed = line.trim_end_matches(['\r', '\n']);
            let text = match (typed.trim().is_empty(), &f.default) {
                (true, Some(d)) => d.clone(),
                (true, None) if f.kind != Kind::Text => continue,
                _ => typed.to_string(),
            };
            match f.parse(&text) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let _ = writeln!(self.err, "  {e}");
                }
            }
        }
    }

    /// The reader of `alias`, asked in the terminal among `available`; Err with no terminal.
    pub(super) fn ask_reader(
        &mut self,
        alias: &str,
        available: &[String],
    ) -> Result<String, String> {
        let missing = || {
            format!(
                "the script's reader \"{alias}\" isn't given: add --reader {alias}=R \
                 (apdustudio-cli readers lists them)"
            )
        };
        if self.args.no_input {
            return Err(missing());
        }
        let Some(input) = self.input.as_mut() else {
            return Err(missing());
        };
        let _ = writeln!(self.err, "Readers:");
        for (i, r) in available.iter().enumerate() {
            let _ = writeln!(self.err, "  {i}  {r}");
        }
        loop {
            let _ = write!(self.err, "Reader for \"{alias}\" (its number or name): ");
            let _ = self.err.flush();
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => return Err(missing()),
                Ok(_) => {}
            }
            let typed = line.trim();
            if typed.is_empty() {
                continue;
            }
            match pick_reader(available, Some(typed)) {
                Ok(r) => return Ok(r),
                Err(e) => {
                    let _ = writeln!(self.err, "  {e}");
                }
            }
        }
    }

    /// `f`'s value: `--param`, else a question in a terminal, else its default. A file the
    /// person didn't choose (the default with no one to ask, an agent's parameter) isn't one
    /// the script may read for that.
    pub(super) fn value(&mut self, f: &Field, what: &str) -> Result<Value, String> {
        if let Some(text) = self.given(&f.name) {
            let v = f
                .parse(&text)
                .map_err(|e| format!("--param {}: {e}", f.name))?;
            return Ok(if self.guard.is_some() {
                v.unchosen()
            } else {
                v
            });
        }
        if self.input.is_some() && !self.args.no_input {
            return self.question(f);
        }
        match &f.default {
            Some(d) => f.parse(d).map(Value::unchosen),
            None => Err(format!(
                "{what} \"{}\" has no value: give it with --param {}=VALUE",
                f.label, f.name
            )),
        }
    }
}

impl Host for Terminal<'_, '_> {
    fn params(&mut self, meta: &Meta, fields: &[Field]) -> Result<Vec<Value>, String> {
        if !meta.description.is_empty() {
            self.line(&[
                ("type", J::s("script")),
                ("description", J::s(&meta.description)),
            ]);
        }
        fields
            .iter()
            .map(|f| self.value(f, "the parameter"))
            .collect()
    }

    fn readers(&mut self, aliases: &[String]) -> Result<(), String> {
        let available = self.system.readers().map_err(card::error_text)?;
        let mut names = Vec::new();
        for alias in &aliases[1..] {
            let name = match self.args.aliased.iter().find(|(a, _)| a == alias) {
                Some((_, r)) => pick_reader(&available, Some(r))
                    .map_err(|e| format!("--reader {alias}={r}: {e}"))?,
                None => self.ask_reader(alias, &available)?,
            };
            names.push(name);
        }
        self.readers
            .connect(self.system.as_mut(), aliases, &names)?;
        let text = self.readers.connected_text(&mut self.link);
        self.note(Note::Info, &text);
        if let Some(d) = &self.decoding {
            for e in &self.readers.extras {
                let atr = e.link.as_ref().and_then(|l| l.status().ok()).map(|s| s.atr);
                d.connected(&e.conn.name, &atr.unwrap_or_default());
            }
        }
        Ok(())
    }

    fn begin(&mut self, at: std::time::Instant) {
        self.session.begin(at);
    }

    fn send(&mut self, cmd: &Outgoing) -> Result<Exchange, String> {
        let alias = cmd.reader.as_deref();
        if let Some(g) = self.guard {
            let (readers, first) = (&mut self.readers, &mut self.link);
            let mut to = || {
                let reader = readers.name(alias).ok()?;
                let link = readers.link(first, alias).ok()??;
                Some(mcp::Destination::of(&reader, None, link))
            };
            if let Err(why) = g(cmd, &mut to) {
                self.note(Note::Error, &why);
                return Err(why);
            }
        }
        let name = self.readers.name(alias)?;
        let link = self.readers.link(&mut self.link, alias)?;
        let (ex, done) = self.session.send(cmd, link, &mut logger(&mut self.journal));
        if self.args.json {
            let step = std::mem::take(&mut self.step);
            let line = exchange_json(
                self.iteration,
                &done,
                &step,
                cmd.expected.as_deref(),
                cmd.plain.as_deref(),
                None,
                self.args.hosted,
            );
            let _ = writeln!(self.out, "{line}");
        }
        if let Some(d) = self.decoding.as_mut() {
            let session = &mut self.session;
            let journal = &mut self.journal;
            let mut notes: Vec<(String, String)> = Vec::new();
            let trees = d.trees(&done, Some(&name), &mut |label, text| {
                session.report_note(label, text, &mut logger(journal));
                notes.push((label.to_string(), text.to_string()));
            });
            if self.args.json {
                // What the decoders said (one that can't decode, their console).
                for (level, text) in notes {
                    let level = if level == "warn" || level == "error" {
                        level
                    } else {
                        "log".into()
                    };
                    self.line(&[
                        ("type", J::s("message")),
                        ("level", J::S(level)),
                        ("text", J::S(text)),
                    ]);
                }
            }
            for t in trees {
                self.session.decoded(
                    Some(&t.by),
                    &t.source,
                    &t.tree,
                    &mut logger(&mut self.journal),
                );
                if self.args.json {
                    let of = of_what(&t, &done);
                    let line = decoded_json(self.iteration, ex.number, &t.by, of, &t.tree);
                    let _ = writeln!(self.out, "{line}");
                }
            }
        }
        self.flush();
        Ok(ex)
    }

    fn decoded(&mut self, number: u32, source: &[u8], tree: &decode::Field) {
        self.session
            .decoded(None, source, tree, &mut logger(&mut self.journal));
        if self.args.json {
            let line = decoded_json(self.iteration, number, SCRIPT, "answer", tree);
            let _ = writeln!(self.out, "{line}");
        }
        self.flush();
    }

    fn amend(&mut self, number: u32, expected: &str) -> Result<Option<String>, String> {
        let (why, done) = self
            .session
            .amend(number, expected, &mut logger(&mut self.journal))?;
        self.line(&[
            ("type", J::s("amend")),
            ("iteration", J::I(self.iteration as i64)),
            ("number", J::I(number as i64)),
            ("expected", J::s(expected)),
            ("verdict", J::s(done.mark.word())),
            ("problem", J::opt(why.as_deref())),
        ]);
        self.flush();
        Ok(why)
    }

    fn reader(&mut self, alias: Option<&str>) -> Result<ReaderInfo, String> {
        self.readers.info(&mut self.link, alias)
    }

    fn reconnect(&mut self, alias: Option<&str>, how: Reconnect) -> Result<ReaderInfo, String> {
        let info = self
            .readers
            .reconnect(self.system.as_mut(), &mut self.link, alias, how)?;
        let label = self.readers.label(alias);
        self.note(
            Note::Info,
            &readers::reconnected_text(&label, how.disposition, &info),
        );
        if how.disposition != Disp::Leave {
            if let Some(d) = &self.decoding {
                d.connected(&info.name, &info.atr);
            }
        }
        Ok(info)
    }

    fn disconnect(&mut self, alias: Option<&str>, disposition: Disp) -> Result<(), String> {
        self.readers
            .disconnect(&mut self.link, alias, disposition)?;
        let label = self.readers.label(alias);
        self.note(Note::Info, &readers::disconnected_text(&label, disposition));
        Ok(())
    }

    fn step(&mut self, text: &str) {
        self.session.step(text);
        self.step = text.trim().to_string();
    }

    fn note(&mut self, note: Note, text: &str) {
        self.session
            .note(note, text, &mut logger(&mut self.journal));
        let kind = if note == Note::File {
            "file"
        } else {
            "message"
        };
        self.line(&[
            ("type", J::s(kind)),
            ("level", J::s(note.label())),
            ("text", J::s(text)),
        ]);
        self.flush();
    }

    fn check(&mut self, passed: bool, text: &str) {
        self.session
            .check(passed, text, &mut logger(&mut self.journal));
        self.line(&[
            ("type", J::s("check")),
            ("passed", J::B(passed)),
            ("text", J::s(text)),
        ]);
        self.flush();
    }

    fn ask(&mut self, field: &Field) -> Result<Value, String> {
        self.value(field, "the question")
    }

    fn form(&mut self, title: &str, fields: &[Field]) -> Result<Vec<Value>, String> {
        if self.input.is_some() && !self.args.no_input && !title.is_empty() {
            let _ = writeln!(self.err, "{title}");
        }
        fields
            .iter()
            .map(|f| self.value(f, "the question"))
            .collect()
    }

    fn show(&mut self, title: &str, view: &View) {
        self.session
            .show(title, view, &mut logger(&mut self.journal));
        let (kind, value) = match view {
            View::Bytes(b) => ("bytes", J::S(hex(b))),
            View::Tree { source, tree } => {
                self.line(&[
                    ("type", J::s("show")),
                    ("title", J::s(title)),
                    ("kind", J::s("tree")),
                    ("bytes", J::S(hex(source))),
                    ("value", J::Raw(tree_json(tree))),
                ]);
                self.flush();
                return;
            }
            View::Table { columns, rows } => {
                let list = |cells: &[String]| {
                    let parts: Vec<String> = cells.iter().map(|c| json_text(c)).collect();
                    format!("[{}]", parts.join(","))
                };
                let rows: Vec<String> = rows.iter().map(|r| list(r)).collect();
                let v = format!(
                    "{{\"columns\":{},\"rows\":[{}]}}",
                    list(columns),
                    rows.join(",")
                );
                ("table", J::Raw(v))
            }
            View::Text(t) => ("text", J::s(t)),
        };
        self.line(&[
            ("type", J::s("show")),
            ("title", J::s(title)),
            ("kind", J::s(kind)),
            ("value", value),
        ]);
        self.flush();
    }

    fn allow(&mut self, _: bool, _: &Path) -> bool {
        // In a terminal, --allow-read and --allow-write allow; nothing is asked.
        false
    }

    fn progress(&mut self, done: f64, total: f64, text: &str) {
        if self.args.json {
            self.line(&[
                ("type", J::s("progress")),
                ("done", J::N(done)),
                ("total", J::N(total)),
                ("text", J::s(text)),
            ]);
        } else {
            let sep = if text.is_empty() { "" } else { ": " };
            let _ = writeln!(self.err, "progress {done} of {total}{sep}{text}");
        }
    }

    fn iteration_done(&mut self) -> bool {
        let (more, _) = self.session.iteration_done(&mut logger(&mut self.journal));
        if more {
            self.iteration += 1;
        }
        self.flush();
        more
    }
}
