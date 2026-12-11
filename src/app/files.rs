// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Script files (open, save) and the log file.

use crate::journal::Journal;
use std::path::PathBuf;

use super::dialogs::{Confirm, Dialog};
use super::transcript::Level;
use super::{ApduStudio, APP_NAME, APP_VERSION};
use crate::scenario::{self, Scenario};

impl ApduStudio {
    /// Open: asks first when the scenario has unsaved changes.
    /// A script of the Recent list: the changes are asked about first, as for Open.
    pub(super) fn open_recent(&mut self, path: PathBuf) {
        if !path.is_file() {
            self.settings.recent.retain(|p| *p != path);
            self.message(format!("{} isn't there any more.", path.display()));
        } else if self.scenario_modified {
            self.pending_open = Some(path);
            self.dialogs.push_back(Dialog::Confirm {
                text: "The script has unsaved changes. Open another one anyway?".into(),
                what: Confirm::OpenDiscarding,
            });
        } else {
            self.open_path(path);
        }
    }

    /// `path` was opened or saved: first in the Recent list (kept when the window closes).
    pub(super) fn remember_file(&mut self, path: &std::path::Path) {
        let r = &mut self.settings.recent;
        r.retain(|p| p != path);
        r.insert(0, path.to_path_buf());
        r.truncate(crate::settings::KEPT_RECENT);
    }

    pub(super) fn do_open_file(&mut self) {
        if self.scenario_modified {
            self.dialogs.push_back(Dialog::Confirm {
                text: "The script has unsaved changes. Open another one anyway?".into(),
                what: Confirm::OpenDiscarding,
            });
        } else {
            self.pick_and_open();
        }
    }

    /// Save: the scenario as it is now, under a name the person picks.
    pub(super) fn save_current(&mut self) {
        if self.js.is_some() {
            self.message("A JavaScript script is edited in your editor: ApduStudio reads it again when it is saved.");
            return;
        }
        let sc = self.scenario.clone();
        if let Err(e) = scenario::check(&sc) {
            self.message(format!("The script can't be saved as it is: {e}."));
            return;
        }
        if self.save_scenario(&sc) {
            self.scenario_modified = false;
        }
    }

    pub(super) fn pick_and_open(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title("Open a script")
            .add_filter(
                "Scripts (*.apdu, *.js)",
                &[scenario::EXTENSION, "js", "mjs"],
            )
            .add_filter("ApduStudio scripts (*.apdu)", &[scenario::EXTENSION])
            .add_filter("JavaScript scripts (*.js)", &["js", "mjs"])
            .add_filter("All files", &["*"]);
        if let Some(dir) = self.file.as_ref().and_then(|f| f.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(path) = dlg.pick_file() else { return };
        self.open_path(path);
    }

    pub(super) fn open_path(&mut self, path: PathBuf) {
        // Windows' own separators: its dialogs don't take a folder written with "/".
        let path = if cfg!(windows) {
            PathBuf::from(path.to_string_lossy().replace('/', "\\"))
        } else {
            path
        };
        if super::script::is_js(&path) {
            self.open_js(path);
            return;
        }
        match scenario::load(&path) {
            Ok(sc) => {
                self.js = None;
                let too_many = sc.too_many;
                self.scenario = sc;
                self.file = Some(path.clone());
                self.index = 0;
                self.command_text.clear();
                self.reset_row_results();
                self.scenario_modified = false;
                if !self.scenario.commands.is_empty() {
                    self.set_index(0);
                }
                self.remember_file(&path);
                let name = path.display().to_string();
                self.status = format!("Opened {name}");
                self.log(&format!("Opened {name}\n"));
                self.transcript.note(
                    Level::Info,
                    format!(
                        "Opened {} ({} commands)",
                        name,
                        self.scenario.commands.len()
                    ),
                );
                if too_many {
                    self.message(format!(
                        "Only the first {} commands of the file were read.",
                        scenario::MAX_COMMANDS
                    ));
                }
                if self.scenario.commands.is_empty() {
                    self.message("The script has no command.");
                }
            }
            Err(e) => self.message(format!("Can't open {}: {e}", path.display())),
        }
    }

    pub(super) fn do_toggle_log(&mut self) {
        if self.log.is_some() {
            self.log("\n");
            self.log = None;
            self.status = format!("Stopped logging to {}", self.log_path.display());
            return;
        }
        if self.log_path.exists() {
            self.dialogs.push_back(Dialog::Confirm {
                text: format!(
                    "{} already exists. Add to it? No starts it again.",
                    self.log_path.display()
                ),
                what: Confirm::ContinueLog,
            });
        } else {
            self.open_log(false);
        }
    }

    pub(super) fn open_log(&mut self, append: bool) {
        let opened = if append {
            Journal::append(&self.log_path)
        } else {
            Journal::create(&self.log_path)
        };
        match opened {
            Ok(j) => {
                self.log = Some(j);
                let mut header = format!("\n{APP_NAME} {APP_VERSION} log\n");
                if !self.reader_name().is_empty() {
                    header.push_str(&format!("Reader: {}\n", self.reader_name()));
                }
                header.push('\n');
                self.log(&header);
                // A failed write has closed it again and said why.
                if self.log.is_some() {
                    self.status = format!("Logging to {}", self.log_path.display());
                }
            }
            Err(e) => self.message(format!(
                "Can't open the log file {}: {e}",
                self.log_path.display()
            )),
        }
    }

    /// **...** beside the log file: where Start log writes, kept in the settings.
    pub(super) fn choose_log_file(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title("Where Start log writes")
            .add_filter("Log files (*.log)", &["log"])
            .add_filter("All files", &["*"]);
        if let Some(d) = self.log_path.parent() {
            dlg = dlg.set_directory(d);
        }
        if let Some(n) = self.log_path.file_name() {
            dlg = dlg.set_file_name(n.to_string_lossy());
        }
        let Some(path) = dlg.save_file() else {
            return;
        };
        self.log_path = path.clone();
        self.settings.log_file = Some(path);
        self.keep_settings("The log file");
    }

    /// **Save** beside Copy: the exchanges shown, as text, or as JSON lines (`.jsonl`) in the
    /// shape of the `exchanges` tool.
    pub(super) fn save_exchanges(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save the exchanges")
            .add_filter("Text (*.txt)", &["txt"])
            .add_filter("JSON lines (*.jsonl)", &["jsonl"])
            .set_file_name("exchanges.txt")
            .save_file()
        else {
            return;
        };
        self.save_exchanges_to(&path);
    }

    pub(super) fn save_exchanges_to(&mut self, path: &std::path::Path) {
        let json = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("json"));
        let text = if json {
            let filter = self.filter.clone();
            self.exchange_entries(|e| filter.matches(e))
                .iter()
                .map(|e| serde_json::to_string(e).expect("an exchange is JSON") + "\n")
                .collect()
        } else {
            self.transcript.to_text_of(&self.filter)
        };
        match crate::settings::write_atomic(path, text.as_bytes()) {
            Ok(()) => self.status = format!("Saved the exchanges in {}", path.display()),
            Err(e) => self.message(format!("Can't save {}: {e}", path.display())),
        }
    }

    pub(super) fn save_scenario(&mut self, sc: &Scenario) -> bool {
        let mut dlg = rfd::FileDialog::new()
            .set_title("Save the script")
            .add_filter("ApduStudio scripts (*.apdu)", &[scenario::EXTENSION])
            .add_filter("All files", &["*"]);
        if let Some(f) = &self.file {
            if let Some(d) = f.parent() {
                dlg = dlg.set_directory(d);
            }
            if let Some(n) = f.file_name() {
                dlg = dlg.set_file_name(n.to_string_lossy());
            }
        } else {
            dlg = dlg.set_file_name(format!("script.{}", scenario::EXTENSION));
        }
        let Some(path) = dlg.save_file() else {
            return false;
        };
        match scenario::save(&path, sc) {
            Ok(()) => {
                self.remember_file(&path);
                self.file = Some(path.clone());
                self.status = format!("Saved {}", path.display());
                true
            }
            Err(e) => {
                self.message(format!("Can't save {}: {e}", path.display()));
                false
            }
        }
    }
}
