// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The readers of a script with several (`meta.readers`): choosing them, remembering them, closing them.

use super::*;

impl ApduStudio {
    /// The run form's fields for `aliases` (`meta.readers`), when the script uses several
    /// readers: the first is the connected card's, each other one chooses among the other
    /// readers, the one chosen last for this script first. Err: too few readers.
    pub(super) fn reader_fields(
        &self,
        aliases: &[String],
        values: &HashMap<String, String>,
    ) -> Result<(Vec<Field>, Vec<String>), String> {
        if aliases.len() < 2 {
            return Ok((Vec::new(), Vec::new()));
        }
        let connected = self.reader_name();
        let others: Vec<String> = self
            .readers
            .iter()
            .filter(|r| **r != connected)
            .cloned()
            .collect();
        if others.len() < aliases.len() - 1 {
            return Err(format!(
                "the script uses {} readers ({}), and this computer has {} other than \
                 {connected}: plug one in, then Refresh",
                aliases.len(),
                aliases.join(", "),
                others.len()
            ));
        }
        let field = |alias: &str, choices: Vec<String>| Field {
            name: format!("{READER_FIELD}{alias}"),
            // The script's name for it, quoted: "Reader of sam" read oddly.
            label: format!("Reader for \"{alias}\""),
            kind: Kind::Choice(choices),
            default: None,
        };
        let mut fields = vec![field(&aliases[0], vec![connected.clone()])];
        let mut texts = vec![connected];
        let mut taken: Vec<String> = Vec::new();
        for alias in &aliases[1..] {
            let name = format!("{READER_FIELD}{alias}");
            let remembered = values
                .get(&name)
                .or_else(|| self.remembered_reader(alias))
                .filter(|v| others.contains(v) && !taken.contains(v));
            let text = remembered
                .or_else(|| others.iter().find(|o| !taken.contains(o)))
                .cloned()
                .unwrap_or_default();
            taken.push(text.clone());
            fields.push(field(alias, others.clone()));
            texts.push(text);
        }
        Ok((fields, texts))
    }

    /// The reader chosen last for `alias` of the open script, in this session or an earlier one.
    pub(in crate::app) fn chosen_reader(&self, alias: &str) -> Option<&String> {
        self.js
            .as_ref()?
            .values
            .get(&format!("{READER_FIELD}{alias}"))
            .or_else(|| self.remembered_reader(alias))
    }

    /// The reader chosen for `alias` of the open script in an earlier session.
    pub(super) fn remembered_reader(&self, alias: &str) -> Option<&String> {
        let path = &self.js.as_ref()?.path;
        self.settings
            .script_readers
            .iter()
            .find(|(p, a, _)| p == path && a == alias)
            .map(|(_, _, r)| r)
    }

    /// Remembers the readers chosen for the open script's aliases, in the settings.
    pub(super) fn remember_readers(&mut self, chosen: &[(String, String)]) {
        let Some(path) = self.js.as_ref().map(|j| j.path.clone()) else {
            return;
        };
        let before = self.settings.script_readers.clone();
        self.settings.remember_readers(&path, chosen);
        if self.settings.script_readers != before {
            self.keep_settings("The choice of readers");
        }
    }

    /// Connects the readers of the script's aliases after the first, as chosen in the form.
    pub(super) fn js_readers(
        &mut self,
        r: &mut JsRun,
        aliases: Vec<String>,
        reply: Sender<Result<(), String>>,
    ) {
        let names = r.chosen.clone();
        if names.len() + 1 != aliases.len() {
            let _ = reply.send(Err("the script's readers weren't chosen".into()));
            return;
        }
        r.aliases = aliases.clone();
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
                rd.connect(system.as_mut(), &aliases, &names)?;
                let text = rd.connected_text(card);
                let atrs = extra_atrs(rd);
                Ok((text, atrs))
            },
            move |app: &mut ApduStudio, answer| {
                let answer = answer
                    .map_err(|e| e.to_string())
                    .and_then(|a: Result<_, String>| a);
                match answer {
                    Ok((text, atrs)) => {
                        app.js_note(&text);
                        app.transcript.note_other_readers(text, atrs);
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

    /// The run's readers other than the connected card's are disconnected, the cards left as
    /// they are.
    pub(in crate::app) fn close_run_readers(&mut self) {
        self.worker.call_quiet(
            |d| {
                d.readers
                    .take()
                    .map(|mut rd| rd.close(Disp::Leave))
                    .unwrap_or_default()
            },
            |app: &mut ApduStudio, failed| {
                for f in failed.unwrap_or_default() {
                    app.transcript
                        .note(Level::Warning, format!("Disconnect failed: {f}"));
                }
            },
        );
    }
}
