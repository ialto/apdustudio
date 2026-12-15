// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `--watch`: runs the script again each time one of its files changes.

use super::*;

/// `--watch`: runs the script, then again each time `wait` gives a file of it that changed,
/// until it gives none (in a terminal, never: Ctrl+C ends). Returns the last run's exit code.
pub(super) fn watch(
    a: &RunArgs,
    open: &SystemOpener,
    mut input: Option<&mut (dyn BufRead + '_)>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    wait: &mut dyn FnMut(&[PathBuf], SystemTime) -> Option<PathBuf>,
) -> u8 {
    loop {
        let mut files = vec![a.file.clone()];
        // A file saved while the script runs counts too.
        let started = SystemTime::now();
        let code = run_once(a, open, input.as_deref_mut(), out, err, &mut files);
        files[1..].sort();
        files.dedup();
        let modules = match files.len() - 1 {
            0 => String::new(),
            1 => " or the module it imports".to_string(),
            n => format!(" or the {n} modules it imports"),
        };
        let name = a.file.file_name().unwrap_or_default().to_string_lossy();
        let _ = out.flush();
        let _ = writeln!(
            err,
            "apdustudio-cli: exit code {code}; waiting for a change to {name}{modules} (Ctrl+C ends)"
        );
        let Some(changed) = wait(&files, started) else {
            return code;
        };
        let shown = changed.display().to_string();
        if a.json {
            let line = json(&[("type", J::s("watch")), ("changed", J::s(&shown))]);
            let _ = writeln!(out, "{line}");
        } else {
            let _ = writeln!(out, "=== {shown} changed: the run starts again\n");
        }
    }
}

/// How often `--watch` looks at the files, and how long a change must last.
pub(super) const POLL: Duration = Duration::from_millis(250);
pub(super) const SETTLE: Duration = Duration::from_millis(150);

/// Each file's time and size; None when it is missing.
pub(super) fn stamps(files: &[PathBuf]) -> Vec<Option<(SystemTime, u64)>> {
    files
        .iter()
        .map(|f| {
            let m = std::fs::metadata(f).ok()?;
            Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
        })
        .collect()
}

/// Waits for one of `files` to change, and to stay so for a moment with the script there (an
/// editor may write in several steps, or replace the file); returns it. One changed since
/// `since` (during the run) has changed already.
pub(super) fn wait_for_change(files: &[PathBuf], since: SystemTime) -> Option<PathBuf> {
    let mut before = stamps(files);
    if let Some(i) = before
        .iter()
        .position(|s| s.is_some_and(|(t, _)| t > since))
    {
        // Seen as changed: from no stamp to its stamp.
        before[i] = None;
    }
    loop {
        let mut now = stamps(files);
        if now == before {
            std::thread::sleep(POLL);
            continue;
        }
        loop {
            std::thread::sleep(SETTLE);
            let again = stamps(files);
            if again == now && again.first().is_some_and(Option::is_some) {
                break;
            }
            now = again;
        }
        let i = before.iter().zip(&now).position(|(b, n)| b != n);
        return Some(files[i.unwrap_or(0)].clone());
    }
}
