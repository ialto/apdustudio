// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! ApduStudio's engine and window, shared by its two programs: `ApduStudio` (the window,
//! `src/main.rs`) and `apdustudio-cli` (scripts run from a terminal or another program,
//! `src/bin/apdustudio-cli.rs`).

pub mod app;
pub(crate) mod card;
pub mod cli;
pub(crate) mod crypto;
pub(crate) mod decode;
pub mod demo;
#[cfg(test)]
mod fuzz;
pub mod icon;
pub(crate) mod iso;
pub(crate) mod journal;
pub(crate) mod js;
pub(crate) mod mcp;
pub(crate) mod pk;
pub mod reader;
pub(crate) mod runner;
pub(crate) mod scenario;
pub mod settings;
pub(crate) mod stack;
pub(crate) mod tlv;
pub(crate) mod worker;

use std::path::PathBuf;

/// The copyright line shown by About.
pub const COPYRIGHT: &str = "© 2026 Ialto";
/// The licence ApduStudio is distributed under.
pub const LICENSE: &str = "Apache License 2.0";
/// Ialto's website, linked from About.
pub const IALTO_URL: &str = "https://ialto.com";

/// What `--show` opens at start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Help,
    About,
    /// With `--demo`: the approval an agent's VERIFY asks, to look at it or capture it.
    Approval,
    /// The Phones dialog.
    Phones,
    /// With `--demo`: the Phones dialog with a sample of the pairing's code.
    Pairing,
    /// With `--demo`: the demo's phone connected, its Card info in the detail.
    CardInfo,
}

/// Command line options of the window.
#[derive(Clone, Debug)]
pub struct Options {
    /// `--expert`: a run doesn't check the card's ATR against the script's `atr:` line.
    pub expert: bool,
    /// `--no-times`: no durations in the log.
    pub no_time: bool,
    /// `--command-buffer N`: the longest command, in bytes.
    pub command_buffer: usize,
    /// `--response-buffer N`: the longest answer, in bytes.
    pub response_buffer: usize,
    /// Captures the window to this file after it has settled, then closes (for checks).
    pub screenshot: Option<PathBuf>,
    /// A simulated reader and card instead of the smart card service.
    pub demo: bool,
    /// `--theme light|dark`, for this run only; else the one kept in the settings.
    pub theme: Option<egui::Theme>,
    /// A script given on the command line, opened at start.
    pub open_file: Option<PathBuf>,
    /// `--show help|about|approval|phones|pairing|card-info`: opens the help, About, (with
    /// `--demo`) a sample of an agent's approval, the Phones dialog, (with `--demo`) a sample of
    /// the pairing's code, or (with `--demo`) the demo phone's Card info at start (with
    /// `--screenshot`, to capture them).
    pub show: Option<Show>,
    /// The settings file (`settings::default_path`); None keeps nothing, as in the tests.
    pub settings: Option<PathBuf>,
    /// Looks up the smart card service's version for About (`stack`); not in the tests, as on
    /// Linux that starts pcscd.
    pub stack: bool,
    /// Options the window doesn't know: it says so at start, having no console.
    pub unknown: Vec<String>,
    /// How long a frame gives a `.apdu` run: as many commands as fit, one at least. Zero: one
    /// command a frame (the tests that follow a run step by step).
    pub run_share: std::time::Duration,
}
