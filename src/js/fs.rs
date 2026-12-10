// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Where a script may read and write files, on Deno's model. Without asking, it reads in its
//! own folder, the library folders and the output folder, and writes in the output folder.
//! Elsewhere, `--allow-read` and `--allow-write` (or the user, in the window) allow it, and a
//! file given as a parameter or chosen by the user may be read. It guards against a wrong
//! path, not against a script written to harm: a link can lead out of an allowed folder.

use std::path::{Component, Path, PathBuf};

/// `p` made absolute (from the current folder) and without `.` or `..`.
pub fn normalize(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether `p` is `dir` or inside it (both normalized); case aside on Windows.
pub fn under(p: &Path, dir: &Path) -> bool {
    let fold = |c: Component| {
        let s = c.as_os_str().to_string_lossy().into_owned();
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    let mut pc = p.components();
    for d in dir.components() {
        match pc.next() {
            Some(c) if fold(c) == fold(d) => {}
            _ => return false,
        }
    }
    true
}

/// A module's name for QuickJS: its normalized path, with `/`.
pub fn module_name(p: &Path) -> String {
    normalize(p).to_string_lossy().replace('\\', "/")
}

/// A size as the exchanges show it: "512 bytes", "1.2 KB", "3.4 MB".
pub fn size_text(n: u64) -> String {
    match n {
        0..1000 => format!("{n} bytes"),
        1000..1_000_000 => format!("{:.1} KB", n as f64 / 1000.0),
        _ => format!("{:.1} MB", n as f64 / 1_000_000.0),
    }
}

/// The folders and files of a run.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The script's folder: relative paths start from it.
    pub script_dir: PathBuf,
    pub libs: Vec<PathBuf>,
    /// Where results go: `--out`, else `out/` beside the script.
    pub out_dir: PathBuf,
    /// Allowed to read: `--allow-read`, files given as parameters or chosen by the user.
    pub read: Vec<PathBuf>,
    /// Allowed to write: `--allow-write`, files chosen by the user.
    pub write: Vec<PathBuf>,
}

impl Places {
    /// The places of the script `script`; every path is normalized.
    pub fn new(script: &Path, libs: &[PathBuf], out: Option<&Path>) -> Places {
        let script_dir = normalize(script.parent().unwrap_or(Path::new(".")));
        let out_dir = match out {
            Some(o) => normalize(o),
            None => script_dir.join("out"),
        };
        Places {
            libs: libs.iter().map(|l| normalize(l)).collect(),
            script_dir,
            out_dir,
            read: Vec::new(),
            write: Vec::new(),
        }
    }

    /// A path a script gives: from the script's folder when relative.
    pub fn resolve(&self, p: &str) -> PathBuf {
        let p = Path::new(p);
        if p.is_absolute() {
            normalize(p)
        } else {
            normalize(&self.script_dir.join(p))
        }
    }

    pub fn may_read(&self, p: &Path) -> bool {
        under(p, &self.script_dir)
            || under(p, &self.out_dir)
            || self.libs.iter().any(|l| under(p, l))
            || self.read.iter().any(|r| under(p, r))
            || self.write.iter().any(|w| under(p, w))
    }

    pub fn may_write(&self, p: &Path) -> bool {
        under(p, &self.out_dir) || self.write.iter().any(|w| under(p, w))
    }

    pub fn grant(&mut self, write: bool, p: &Path) {
        let p = normalize(p);
        if write {
            self.write.push(p);
        } else {
            self.read.push(p);
        }
    }

    /// `p` as the exchanges show it: from the script's folder when inside it.
    pub fn display(&self, p: &Path) -> String {
        match p.strip_prefix(&self.script_dir) {
            Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
            _ => p.to_string_lossy().into_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_read_and_write_where_they_may() {
        let root = normalize(Path::new("work"));
        let script = root.join("cards").join("read.js");
        let p = Places::new(&script, &[root.join("lib")], None);
        assert!(p.may_read(&p.resolve("keys/k.pem")));
        assert!(p.may_read(&root.join("lib").join("calypso").join("x.js")));
        assert!(!p.may_read(&p.resolve("../secret.txt")));
        assert!(!p.may_write(&p.resolve("keys/k.pem")));
        assert!(p.may_write(&p.resolve("out/results.json")));
        assert!(!p.may_write(&p.resolve("out/../read.js")));
        let mut p = p;
        p.grant(true, &root.join("results"));
        assert!(p.may_write(&root.join("results").join("a.txt")));
        assert!(p.may_read(&root.join("results").join("a.txt")));
        assert_eq!(p.display(&p.resolve("out/r.json")), "out/r.json");
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(1234), "1.2 KB");
    }
}
