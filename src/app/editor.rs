// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The editor a JavaScript script opens in (**Open in ...**): the program chosen in the
//! window, else Visual Studio Code, else the system's text editor. Never the system's default
//! action for the file: on Windows it runs `.js` files (Windows Script Host).
//!
//! Known editors are told the line and column to show; others get the file only.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// How an editor is told the line and column to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jump {
    /// `-g file:line:col`: Visual Studio Code and its relatives.
    Goto,
    /// `file:line:col`: Sublime Text, Zed.
    Suffix,
    /// `-nLINE -cCOL file`: Notepad++.
    NotepadPlusPlus,
    /// `--line L --column C file`: the JetBrains IDEs.
    JetBrains,
    /// The file only.
    No,
}

/// An editor and how to start it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Editor {
    /// What **Open in ...** says: "Visual Studio Code", "Notepad"...
    pub(super) name: String,
    program: PathBuf,
    /// Arguments before the file's (`open -t`).
    lead: Vec<OsString>,
    jump: Jump,
}

/// The editor scripts open in, and the chosen program when it is missing.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Found {
    pub(super) editor: Editor,
    /// Chosen in the window.
    pub(super) chosen: bool,
    /// The program chosen in the window, which isn't there any more.
    pub(super) missing: Option<PathBuf>,
}

/// The name and the jump of a known editor, from its program's file name without extension:
/// `code`, `sublime_text`, `idea64`...
fn known(stem: &str) -> Option<(&'static str, Jump)> {
    let stem = stem.to_lowercase();
    let stem = stem.strip_suffix("64").unwrap_or(&stem);
    Some(match stem {
        "code" | "visual studio code" => ("Visual Studio Code", Jump::Goto),
        "code - insiders" | "code-insiders" | "visual studio code - insiders" => {
            ("Visual Studio Code Insiders", Jump::Goto)
        }
        "codium" | "vscodium" => ("VSCodium", Jump::Goto),
        "cursor" => ("Cursor", Jump::Goto),
        "windsurf" => ("Windsurf", Jump::Goto),
        "subl" | "sublime_text" | "sublime text" => ("Sublime Text", Jump::Suffix),
        "zed" => ("Zed", Jump::Suffix),
        "notepad++" => ("Notepad++", Jump::NotepadPlusPlus),
        "idea" | "intellij idea" => ("IntelliJ IDEA", Jump::JetBrains),
        "webstorm" => ("WebStorm", Jump::JetBrains),
        "pycharm" => ("PyCharm", Jump::JetBrains),
        "rider" => ("Rider", Jump::JetBrains),
        "clion" => ("CLion", Jump::JetBrains),
        "rustrover" => ("RustRover", Jump::JetBrains),
        "goland" => ("GoLand", Jump::JetBrains),
        "phpstorm" => ("PhpStorm", Jump::JetBrains),
        "notepad" => ("Notepad", Jump::No),
        _ => return None,
    })
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

impl Editor {
    /// The editor `program` is: a known one goes to the line, another gets the file only.
    pub(super) fn of_program(program: &Path) -> Editor {
        // A macOS application: the command inside the bundle when it has a known one, else
        // `open -a`.
        if program.extension().is_some_and(|e| e == "app") && program.is_dir() {
            let name = stem(program);
            for inside in [
                "Contents/Resources/app/bin/code",
                "Contents/SharedSupport/bin/subl",
            ] {
                let bin = program.join(inside);
                if bin.is_file() {
                    return Editor {
                        name,
                        ..Editor::of_program(&bin)
                    };
                }
            }
            return Editor {
                name,
                program: PathBuf::from("open"),
                lead: vec!["-a".into(), program.into()],
                jump: Jump::No,
            };
        }
        let stem = stem(program);
        let (name, jump) = match known(&stem) {
            Some((n, j)) => (n.to_string(), j),
            None => (stem, Jump::No),
        };
        Editor {
            name,
            program: program.to_path_buf(),
            lead: Vec::new(),
            jump,
        }
    }

    /// Whether it shows the line and column it is given.
    pub(super) fn goes_to_lines(&self) -> bool {
        self.jump != Jump::No
    }

    /// The program and its arguments to open `file`, at `place` (line, column) if it can.
    fn command(&self, file: &Path, place: Option<(u32, u32)>) -> (PathBuf, Vec<OsString>) {
        let mut args = self.lead.clone();
        let at = |l: u32, c: u32| OsString::from(format!("{}:{l}:{c}", file.display()));
        match (self.jump, place) {
            (Jump::Goto, Some((l, c))) => args.extend(["-g".into(), at(l, c)]),
            (Jump::Suffix, Some((l, c))) => args.push(at(l, c)),
            (Jump::NotepadPlusPlus, Some((l, c))) => args.extend([
                format!("-n{l}").into(),
                format!("-c{c}").into(),
                file.into(),
            ]),
            (Jump::JetBrains, Some((l, c))) => args.extend([
                "--line".into(),
                l.to_string().into(),
                "--column".into(),
                c.to_string().into(),
                file.into(),
            ]),
            _ => args.push(file.into()),
        }
        (self.program.clone(), args)
    }

    /// The command as the window shows it: the program and the arguments before the file.
    pub(super) fn shown(&self) -> String {
        let mut s = self.program.display().to_string();
        for a in &self.lead {
            s.push(' ');
            s.push_str(&a.to_string_lossy());
        }
        s
    }

    /// Opens `file` at `place` (line, column).
    pub(super) fn open(&self, file: &Path, place: Option<(u32, u32)>) -> Result<(), String> {
        let (program, args) = self.command(file, place);
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window for a .cmd such as code.cmd.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        // Waited for, so that it leaves nothing behind when it ends.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// A program on the PATH, if there is one.
fn on_path(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.cmd"), format!("{name}.exe")]
    } else {
        vec![name.to_string()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// Visual Studio Code: on the PATH, else where its installers put it.
fn vs_code() -> Option<PathBuf> {
    if let Some(p) = on_path("code") {
        return Some(p);
    }
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let places: Vec<PathBuf> = if cfg!(windows) {
        [
            var("LOCALAPPDATA").map(|d| d.join(r"Programs\Microsoft VS Code\bin\code.cmd")),
            var("ProgramFiles").map(|d| d.join(r"Microsoft VS Code\bin\code.cmd")),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else if cfg!(target_os = "macos") {
        let bundle = "Visual Studio Code.app/Contents/Resources/app/bin/code";
        [
            Some(Path::new("/Applications").join(bundle)),
            var("HOME").map(|h| h.join("Applications").join(bundle)),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        Vec::new()
    };
    places.into_iter().find(|p| p.is_file())
}

/// The system's text editor: Notepad, TextEdit (or the text editor chosen in macOS), or the
/// application the desktop opens the file with on Linux.
fn system_editor() -> Editor {
    if cfg!(windows) {
        let program = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join(r"System32\notepad.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("notepad.exe"));
        Editor {
            name: "Notepad".into(),
            program,
            lead: Vec::new(),
            jump: Jump::No,
        }
    } else if cfg!(target_os = "macos") {
        Editor {
            name: "the text editor".into(),
            program: PathBuf::from("open"),
            lead: vec!["-t".into()],
            jump: Jump::No,
        }
    } else {
        Editor {
            name: "the desktop's application".into(),
            program: PathBuf::from("xdg-open"),
            lead: Vec::new(),
            jump: Jump::No,
        }
    }
}

/// The editor scripts open in: `chosen` when it is there, else Visual Studio Code, else the
/// system's text editor.
pub(super) fn find(chosen: Option<&Path>) -> Found {
    if let Some(p) = chosen.filter(|p| p.exists()) {
        return Found {
            editor: Editor::of_program(p),
            chosen: true,
            missing: None,
        };
    }
    Found {
        editor: vs_code()
            .map(|p| Editor::of_program(&p))
            .unwrap_or_else(system_editor),
        chosen: false,
        missing: chosen.map(Path::to_path_buf),
    }
}

/// The default editor, as the window describes it.
pub(super) fn default_name() -> &'static str {
    if cfg!(windows) {
        "Visual Studio Code if it is installed, else Notepad"
    } else if cfg!(target_os = "macos") {
        "Visual Studio Code if it is installed, else the text editor"
    } else {
        "Visual Studio Code if it is installed, else the desktop's application"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(e: &Editor, file: &str) -> Vec<String> {
        let (program, args) = e.command(Path::new(file), Some((45, 86)));
        std::iter::once(program.display().to_string())
            .chain(args.iter().map(|a| a.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn known_editors_go_to_the_line() {
        let cases: [(&str, &str, &[&str]); 9] = [
            (
                "code.cmd",
                "Visual Studio Code",
                &["code.cmd", "-g", "s.js:45:86"],
            ),
            (
                "Code.exe",
                "Visual Studio Code",
                &["Code.exe", "-g", "s.js:45:86"],
            ),
            ("Cursor.exe", "Cursor", &["Cursor.exe", "-g", "s.js:45:86"]),
            (
                "sublime_text.exe",
                "Sublime Text",
                &["sublime_text.exe", "s.js:45:86"],
            ),
            ("subl", "Sublime Text", &["subl", "s.js:45:86"]),
            ("zed", "Zed", &["zed", "s.js:45:86"]),
            (
                "notepad++.exe",
                "Notepad++",
                &["notepad++.exe", "-n45", "-c86", "s.js"],
            ),
            (
                "idea64.exe",
                "IntelliJ IDEA",
                &["idea64.exe", "--line", "45", "--column", "86", "s.js"],
            ),
            (
                "webstorm",
                "WebStorm",
                &["webstorm", "--line", "45", "--column", "86", "s.js"],
            ),
        ];
        for (program, name, expected) in cases {
            let e = Editor::of_program(Path::new(program));
            assert_eq!(e.name, name, "{program}");
            assert!(e.goes_to_lines(), "{program}");
            assert_eq!(line(&e, "s.js"), expected, "{program}");
        }
    }

    #[test]
    fn other_editors_get_the_file_only() {
        // A path of the system the tests run on: on Linux and macOS, a backslash is part of a
        // file's name.
        let notepad = Path::new("Windows").join("System32").join("notepad.exe");
        let e = Editor::of_program(&notepad);
        assert_eq!(e.name, "Notepad");
        assert!(!e.goes_to_lines());
        let program = notepad.display().to_string();
        assert_eq!(line(&e, "s.js"), [program.as_str(), "s.js"]);
        let e = Editor::of_program(Path::new("/usr/bin/gedit"));
        assert_eq!(
            e.name, "gedit",
            "an unknown program is named after its file"
        );
        assert_eq!(line(&e, "s.js"), ["/usr/bin/gedit", "s.js"]);
    }

    #[test]
    fn without_a_place_the_file_alone_is_given() {
        let e = Editor::of_program(Path::new("code.cmd"));
        let (_, args) = e.command(Path::new("s.js"), None);
        assert_eq!(args, [OsString::from("s.js")]);
    }

    #[test]
    fn a_missing_choice_falls_back_and_says_so() {
        let gone = std::env::temp_dir().join("apdu-studio-no-such-editor.exe");
        let f = find(Some(&gone));
        assert!(!f.chosen);
        assert_eq!(f.missing.as_deref(), Some(gone.as_path()));
        assert!(!f.editor.name.is_empty());
        let none = find(None);
        assert_eq!(none.missing, None);
        assert_eq!(none.editor, f.editor, "the default either way");
    }

    #[test]
    fn a_program_that_is_there_is_used() {
        let me = std::env::current_exe().expect("the test's own executable");
        let f = find(Some(&me));
        assert!(f.chosen);
        assert_eq!(f.missing, None);
        assert_eq!(f.editor.shown(), me.display().to_string());
    }

    #[test]
    fn the_default_never_is_the_systems_default_action() {
        // On Windows that action runs .js files: the default is an editor.
        let e = find(None).editor;
        let shown = e.shown().to_lowercase();
        assert!(!shown.contains("explorer"), "{shown}");
        assert!(
            !shown.ends_with("cmd.exe") && !shown.contains("wscript"),
            "{shown}"
        );
    }
}
