// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What the Script panel sets: the editor scripts open in, and the library folders.

use super::*;

impl ApduStudio {
    /// Opens the script in the developer's editor, at the place its last run stopped.
    pub(in crate::app) fn open_in_editor(&mut self) {
        let Some(js) = self.js.as_ref() else {
            return;
        };
        let (file, place) = match &js.failure {
            Some(l) => (l.file.clone(), Some((l.line, l.column))),
            None => (js.path.clone(), None),
        };
        let editor = &js.editor.editor;
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match editor.open(&file, place) {
            Ok(()) => self.status = format!("Opened {name} in {}.", editor.name),
            Err(e) => {
                let e = format!("Can't open {} in {}: {e}", file.display(), editor.name);
                self.message(e);
            }
        }
    }

    /// Chooses the program scripts open in, kept in the settings.
    pub(in crate::app) fn choose_editor(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("The program scripts open in");
        if cfg!(windows) {
            dlg = dlg
                .add_filter("Programs (*.exe, *.cmd, *.bat)", &["exe", "cmd", "bat"])
                .add_filter("All files", &["*"]);
        }
        let start = match self.settings.editor.as_ref().and_then(|p| p.parent()) {
            Some(dir) if dir.is_dir() => Some(dir.to_path_buf()),
            _ if cfg!(windows) => std::env::var_os("ProgramFiles").map(PathBuf::from),
            _ if cfg!(target_os = "macos") => Some(PathBuf::from("/Applications")),
            _ => None,
        };
        if let Some(dir) = start {
            dlg = dlg.set_directory(dir);
        }
        let Some(path) = dlg.pick_file() else { return };
        self.settings.editor = Some(path);
        self.keep_settings("The editor");
        self.find_editor();
    }

    /// Goes back to the default editor.
    pub(in crate::app) fn default_editor(&mut self) {
        self.settings.editor = None;
        self.keep_settings("The editor");
        self.find_editor();
    }

    pub(super) fn find_editor(&mut self) {
        let found = editor::find(self.settings.editor.as_deref());
        self.status = format!("Scripts open in {}.", found.editor.name);
        if let Some(js) = self.js.as_mut() {
            js.editor = found;
        }
    }

    /// Adds a library folder, kept in the settings.
    pub(in crate::app) fn add_library(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("A folder of JavaScript libraries");
        if let Some(dir) = self.js.as_ref().and_then(|j| j.path.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(dir) = dlg.pick_folder() else { return };
        if !self.settings.libraries.contains(&dir) {
            self.settings.libraries.push(dir);
            self.keep_settings("The library folders");
        }
        if let Some(path) = self.js.as_ref().map(|j| j.path.clone()) {
            self.open_js(path);
        }
    }

    /// Forgets the library folders.
    pub(in crate::app) fn clear_libraries(&mut self) {
        self.settings.libraries.clear();
        self.keep_settings("The library folders");
        if let Some(path) = self.js.as_ref().map(|j| j.path.clone()) {
            self.open_js(path);
        }
    }
}
