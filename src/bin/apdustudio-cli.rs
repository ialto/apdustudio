// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `apdustudio-cli`: ApduStudio's scenarios run from a terminal or a script (see `cli`). A
//! console program of its own, so that on Windows too the terminal waits for it and gets its
//! output and exit code. `--demo` uses the window's simulated reader and card.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|a| a == "--demo");
    args.retain(|a| a != "--demo");
    // An agent on the simulated reader stays off the window's readers.
    if demo && args.first().map(String::as_str) == Some("mcp") {
        args.push("--no-window".into());
    }
    let opener = if demo {
        apdu_studio::demo::system().opener()
    } else {
        apdu_studio::reader::PcscSystem::opener()
    };
    // Questions are asked only in a terminal; elsewhere --param answers them. The MCP server
    // reads its messages on a thread of its own: standard input stays unlocked.
    let stdin = std::io::stdin();
    let terminal =
        std::io::IsTerminal::is_terminal(&stdin) && args.first().map(String::as_str) != Some("mcp");
    let mut lock = terminal.then(|| stdin.lock());
    let input = lock.as_mut().map(|l| l as &mut dyn std::io::BufRead);
    let code = apdu_studio::cli::main(
        &args,
        opener,
        input,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    ExitCode::from(code)
}
