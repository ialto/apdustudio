// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli`: ApduStudio's scenarios run from a terminal or a script (see `cli`). A
//! console program of its own, so that on Windows too the terminal waits for it and gets its
//! output and exit code. `--demo` uses the window's simulated readers; the phones come after
//! PC/SC's readers (`reader::phone`).

use std::process::ExitCode;

fn main() -> ExitCode {
    // An argument that isn't text (a file name on Linux, say) is said, not a panic.
    let mut args = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(a) => args.push(a),
            Err(a) => {
                eprintln!(
                    "apdustudio-cli: an argument isn't valid text: {}",
                    a.to_string_lossy()
                );
                return ExitCode::from(apdu_studio::cli::USAGE_ERROR);
            }
        }
    }
    let demo = args.iter().any(|a| a == "--demo");
    args.retain(|a| a != "--demo");
    // An agent on the simulated reader stays off the window's readers.
    if demo && args.first().map(String::as_str) == Some("mcp") {
        args.push("--no-window".into());
    }
    // The phones: the paired ones while --phones listens, the simulated one with --demo.
    let phones = apdu_studio::reader::phone::Phones::default();
    let opener = if demo {
        apdu_studio::demo::opener(&phones)
    } else {
        apdu_studio::reader::phone::opener(
            apdu_studio::reader::PcscSystem::raw_opener(),
            phones.clone(),
        )
    };
    // Questions are asked only in a terminal; elsewhere --param answers them. The MCP server
    // reads its messages on a thread of its own: standard input stays unlocked.
    let stdin = std::io::stdin();
    let terminal =
        std::io::IsTerminal::is_terminal(&stdin) && args.first().map(String::as_str) != Some("mcp");
    let mut lock = terminal.then(|| stdin.lock());
    let input = lock.as_mut().map(|l| l as &mut dyn std::io::BufRead);
    let code = apdu_studio::cli::main_with_phones(
        &args,
        apdu_studio::settings::default_path(),
        opener,
        &phones,
        input,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    ExitCode::from(code)
}
