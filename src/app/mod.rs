// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The ApduStudio window: a connection bar, the scenario, the exchanges and a command line.
//!
//! - `actions`: what each control does, through the reader thread (`actions/`: the connection,
//!   the readings, sending);
//! - `agent`: the agents' calls, from `apdustudio-cli mcp`;
//! - `files`: scenario files and the log file;
//! - `run`: running the script, one command per frame;
//! - `script`: JavaScript scripts (`script/`: opening, the run, its requests, its readers, the
//!   editor and library folders);
//! - `transcript`: the exchanges of the session;
//! - `view`: the window's panels (`view/`: the connection bar, the Script panel of each kind of
//!   script, the exchanges, the command bar);
//! - `dialogs`: the few questions that need an answer before going on;
//! - `phones`: phones as readers: the Phones dialog, the pairing;
//! - `help`: the help window (F1), its topics as data (`help/topics.rs`);
//! - `widgets`: the theme and small drawing helpers.

mod actions;
mod agent;
mod console;
mod decoders;
mod detail;
mod dialogs;
mod editing;
mod editor;
mod files;
mod help;
mod local_time;
mod phones;
mod run;
mod script;
#[cfg(test)]
mod tests;
mod transcript;
mod view;
mod widgets;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::journal::Journal;
use crate::reader::phone::Phones;
use crate::reader::{Disp, Proto, Share, SystemOpener};
use crate::runner::{time_taken, Mark, Run};
use crate::scenario::{Command, Scenario, Target};
use crate::settings::{self, Settings};
use crate::worker::Worker;
use crate::Options;
use dialogs::Dialog;
use egui::Ui;
use transcript::{Level, Transcript};

pub const APP_NAME: &str = "ApduStudio";
/// The version, from Cargo.toml: the one place it is set.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The commit a CI build was made from (`APDU_STUDIO_COMMIT`, set by the workflows); None for a
/// build made elsewhere.
pub const BUILD_COMMIT: Option<&str> = option_env!("APDU_STUDIO_COMMIT");

/// The build, as the About box and the window title show it: "a1b2c3d" (the commit's first
/// seven digits) for a CI build, else "local build".
pub fn build_label() -> String {
    match BUILD_COMMIT.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => c.get(..7).unwrap_or(c).to_string(),
        None => "local build".to_string(),
    }
}

/// "ApduStudio 1.0.0 (a1b2c3d)", or "ApduStudio 1.0.0 (local build)".
pub fn version_line() -> String {
    format!("{} {} ({})", APP_NAME, APP_VERSION, build_label())
}
/// The window's size at start, and the smallest it may get.
pub const WINDOW_SIZE: [f32; 2] = [1180.0, 720.0];
pub const MIN_WINDOW_SIZE: [f32; 2] = [900.0, 540.0];
const LOG_NAME: &str = "ApduStudio.log";

/// Where Start log writes. On Windows, next to the program. Elsewhere the program usually sits
/// in a folder people can't write to (`/usr/bin`, an app bundle), so the log goes to the folder
/// ApduStudio was started from, or the home folder when that is `/` or read-only, as for an
/// application opened from Finder (`settings::log_folder`).
fn log_path() -> PathBuf {
    let folder = if cfg!(windows) {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from))
    } else {
        Some(crate::settings::log_folder())
    };
    folder
        .map(|d| d.join(LOG_NAME))
        .unwrap_or_else(|| PathBuf::from(LOG_NAME))
}
/// Commands remembered by the command line.
const MAX_HISTORY: usize = 200;
/// The longest a closing window waits for its run, its agent's call and the card's
/// disconnection.
const QUIT_WAIT: Duration = Duration::from_secs(3);

/// How long a job of the person's waits for the reader before the status says Esc stops it.
const SLOW: Duration = Duration::from_secs(1);

/// The open connection, as the connection bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardInfo {
    pub(super) share: Share,
    /// The protocol asked for, and the one the card uses.
    pub(super) proto: Proto,
    pub(super) protocol: String,
    pub(super) atr: Vec<u8>,
    /// What the reader told of the card as it found it, a phone's: `reader().contactless`.
    pub(super) contactless: Option<crate::reader::Contactless>,
}

/// How a scenario command went the last time it was sent.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RowResult {
    pub(super) mark: Mark,
    /// The status word, or why there is none ("error", "skipped").
    pub(super) short: String,
}

pub struct ApduStudio {
    opts: Options,
    /// Every reader call runs on this thread (PC/SC, or a fake reader in tests).
    worker: Worker<ApduStudio>,
    /// The smart card service was opened.
    service: bool,
    readers: Vec<String>,
    reader: Option<usize>,
    /// A card connection is open (it lives on the reader thread).
    card_open: bool,
    card_info: Option<CardInfo>,
    /// The connection bar's choices.
    share: Share,
    proto: Proto,
    disp: Disp,
    /// Waiting for a card to connect to, with these settings.
    waiting: Option<(Share, Proto)>,

    scenario: Scenario,
    /// The scenario was edited since it was opened or saved.
    scenario_modified: bool,
    file: Option<PathBuf>,
    /// The selected scenario row.
    index: usize,
    /// How each scenario row went last time (same length as the scenario).
    row_results: Vec<Option<RowResult>>,
    /// The command line.
    command_text: String,
    history: Vec<String>,
    /// Where ↑/↓ are in the history (None: the line being typed).
    history_pos: Option<usize>,

    transcript: Transcript,
    status: String,

    /// The open log file. It is closed, and the person told, when a write fails.
    log: Option<Journal>,
    log_path: PathBuf,

    repeat_count: String,
    escape_text: String,
    escape_history: Vec<String>,

    dialogs: VecDeque<Dialog>,
    /// The open JavaScript script (the scenario is then empty).
    js: Option<script::JsScript>,
    /// The JavaScript run going on, or the console's entry.
    js_run: Option<script::JsRun>,
    /// The command line's JavaScript mode.
    console: console::JsConsole,
    /// The scenario run; away on the reader thread while one of its steps runs.
    run: Option<Run>,
    /// The commands of the run going on, as it started: shared with the reader thread, not
    /// copied at each command.
    run_commands: std::sync::Arc<[crate::scenario::Command]>,
    /// A scenario run is going on.
    running: bool,
    /// Stop was asked while a step was on the reader thread: stop when it comes back.
    stop_requested: bool,
    /// Waiting for a card: the last check found one in the reader.
    card_seen: bool,
    /// The last look at the selected reader: its name, whether a card was in it, and the
    /// reader's count of cards in and out (`ReaderStatus::events`; None after the window
    /// connected again, which may count).
    seen: Option<(String, bool, Option<u32>)>,
    /// The connected card was taken out: the connection is lost until Reconnect.
    card_removed: bool,
    /// Why the connection's phone isn't there, its link down or its reader off (the phone's
    /// words): the connection waits, and goes on only if the phone comes back with the card
    /// still activated (phone link §8.2).
    phone_away: Option<String>,
    /// The commands ApduStudio stopped waiting for that the window told of, while their
    /// readers haven't answered (`reader::stall`), and whether each was the person's.
    stalls: Vec<(crate::reader::stall::Stall, bool)>,
    /// The window's last give-up of a wait for a reader, until a look at the readers sent after
    /// the jobs it gave up tells the stall they left: why ("when the run was stopped"), when the
    /// first of them was sent, and the number of the last. A stall is the person's only if its
    /// command was sent between the first's sending and the last's end on the reader thread
    /// (`Worker::given_up_ended`), however late the thread got to it: an agent's call stalled
    /// before or after (the reader thread does one job at a time) is the agent's.
    gave_up: Option<(&'static str, Instant, u64)>,
    /// What the window decided of each give-up and stall, for a test's failure to tell.
    #[cfg(test)]
    stall_log: Vec<String>,
    /// A command of the person's has waited long enough for the status to say Esc stops it.
    slow_said: bool,
    /// What the exchanges list shows (Find, Problems only).
    filter: transcript::Filter,
    last_presence_check: Option<Instant>,

    /// Where the scenario panel's parts were on the last frame.
    scenario_layout: ScenarioLayout,
    /// The rows that ran past their pane on the last frame, as egui lets a row do with nothing
    /// to show it: none should, at any size.
    #[cfg(test)]
    overflows: Vec<&'static str>,
    /// What is kept between runs (the theme), as read at start and changed since.
    settings: Settings,
    /// The settings file couldn't be read at the start: it is never written over.
    settings_unreadable: bool,
    /// The window is closing, since then: the run and the agent's call stop, the card is
    /// disconnected as the connection bar says; true once that disconnection was asked.
    quitting: Option<(Instant, bool)>,
    /// The recent script to open once the person agreed to drop the changes.
    pending_open: Option<PathBuf>,
    /// The window closes now: nothing is left to wait for.
    may_close: bool,
    /// The help window (F1).
    help: help::HelpState,
    /// The registered decoders.
    decoders: decoders::DecoderState,
    /// The agents' calls.
    agent: agent::AgentState,
    /// The phones: listening for them, pairing them.
    phone: phones::PhoneState,

    frames: u32,
    shot_requested: bool,
    /// The last pass drew nothing: the window doesn't show (minimized), and eframe runs its
    /// work alone (`unseen`).
    hidden: bool,
    /// The questions for the person the window held at the last pass: a new one flashes the
    /// taskbar button (`call_attention`).
    asking: usize,
}

/// The keys of a frame the window's work answers; none in a pass that draws nothing.
#[derive(Default, Clone, Copy)]
struct Keys {
    esc: bool,
    f1: bool,
    f5: bool,
}

/// The time a run takes in a pass of a window that doesn't show: eframe runs such a pass every
/// 100 ms at most, and draws nothing, so the run goes about as fast as in a window that shows.
const HIDDEN_SHARE: Duration = Duration::from_millis(100);

/// The scenario panel's measures on the last frame: what the list must leave below it (its
/// frame, the gap and the row editor), and where things were, for the tests.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
struct ScenarioLayout {
    below: f32,
    list: egui::Rect,
    panel: egui::Rect,
    content_bottom: f32,
}

impl Default for ScenarioLayout {
    fn default() -> Self {
        Self {
            // A guess for the first frame, which is laid out again with the measure.
            below: 112.0,
            list: egui::Rect::NOTHING,
            panel: egui::Rect::NOTHING,
            content_bottom: 0.0,
        }
    }
}

impl ApduStudio {
    /// The window, on the smart card service `open_system` gives, which lists the phones
    /// `phones` lists after its readers (`reader::phone::opener`).
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        opts: Options,
        open_system: SystemOpener,
        phones: Phones,
    ) -> Self {
        widgets::apply_style(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        phones.on_change(move || ctx.request_repaint());
        let mut app = Self::create_with(opts, open_system, phones);
        app.apply_theme(&cc.egui_ctx);
        if app.serves_agents() {
            let name = crate::mcp::channel::default_name();
            app.listen_for_agents(&name, Some(cc.egui_ctx.clone()));
        }
        app
    }

    /// The theme at start: `--theme` for this run, else the one kept in the settings.
    fn apply_theme(&self, ctx: &egui::Context) {
        match self.opts.theme {
            Some(t) => ctx.set_theme(t),
            None => ctx.set_theme(self.settings.theme),
        }
    }

    /// The theme chosen in the window: used at once, and kept for the next runs.
    pub(super) fn choose_theme(&mut self, ctx: &egui::Context, theme: egui::ThemePreference) {
        ctx.set_theme(theme);
        if theme == self.settings.theme {
            return;
        }
        self.settings.theme = theme;
        self.keep_settings("The theme");
    }

    /// Whether GET RESPONSE follows 61xx and a new Le follows 6Cxx: used at once, and kept.
    pub(super) fn set_follow_up(&mut self, on: bool) {
        if on == self.settings.follow_up {
            return;
        }
        self.settings.follow_up = on;
        self.keep_settings("The 61xx / 6Cxx choice");
    }

    /// Keeps what the next session starts from: the histories of the command line and of the
    /// CCID escape field, the chosen reader and the recent scripts. Quietly: the window is closing, and the
    /// settings' own changes said already when they couldn't be kept.
    fn keep_session(&mut self) {
        let n = settings::KEPT_HISTORY;
        let history = self.history[self.history.len().saturating_sub(n)..].to_vec();
        let escapes: Vec<String> = self.escape_history.iter().take(n).cloned().collect();
        let reader = Some(self.reader_name()).filter(|r| !r.is_empty());
        let s = &mut self.settings;
        s.history = history;
        s.escape_history = escapes;
        if reader.is_some() {
            s.last_reader = reader;
        }
        self.phones_from_disk();
        if let Some(path) = &self.opts.settings {
            if !self.settings.is_newer() && !self.settings_unreadable {
                let _ = settings::save(path, &self.settings);
            }
        }
    }

    /// Writes the settings for the next runs; `what` names the change in the message if it
    /// can't be kept. The paired phones are the file's: `apdustudio-cli phone` changes them
    /// too.
    fn keep_settings(&mut self, what: &str) {
        self.phones_from_disk();
        self.write_settings(what);
    }

    /// Writes the settings as they are.
    fn write_settings(&mut self, what: &str) {
        let Some(path) = self.opts.settings.clone() else {
            return;
        };
        if self.settings.is_newer() {
            self.message(format!(
                "{what} is not kept: {} was written by a newer version of {}.",
                path.display(),
                APP_NAME
            ));
        } else if self.settings_unreadable {
            self.message(format!(
                "{what} is not kept: {} couldn't be read when {} started, and isn't written \
                 over.",
                path.display(),
                APP_NAME
            ));
        } else if let Err(e) = settings::save(&path, &self.settings) {
            self.message(format!(
                "{what} could not be kept: writing {} failed: {}",
                path.display(),
                e
            ));
        }
    }

    /// The app state without a window: `open_system` gives it the smart card service.
    pub fn create(opts: Options, open_system: SystemOpener) -> Self {
        Self::create_with(opts, open_system, Phones::default())
    }

    /// As `create`, with the phones `open_system` lists after its readers.
    pub fn create_with(opts: Options, open_system: SystemOpener, phones: Phones) -> Self {
        let (kept, unreadable) = match &opts.settings {
            Some(p) => settings::load(p),
            None => (Settings::default(), None),
        };
        let log_path = kept.log_file.clone().unwrap_or_else(log_path);
        phones.set_timeout(kept.phone_time());

        let mut app = ApduStudio {
            opts,
            worker: Worker::spawn(open_system),
            service: false,
            readers: Vec::new(),
            reader: None,
            card_open: false,
            card_info: None,
            share: Share::Shared,
            proto: Proto::Any,
            disp: Disp::PowerDown,
            waiting: None,
            scenario: Scenario::default(),
            scenario_modified: false,
            file: None,
            index: 0,
            row_results: Vec::new(),
            command_text: String::new(),
            // The commands of the last sessions: Up goes back through them.
            history: kept.history.clone(),
            history_pos: None,
            transcript: Transcript::new(),
            status: String::new(),
            log: None,
            log_path,
            repeat_count: "1".to_string(),
            // Empty at first: an escape command means something only to one reader.
            escape_text: String::new(),
            escape_history: kept.escape_history.clone(),
            dialogs: VecDeque::new(),
            js: None,
            js_run: None,
            console: console::JsConsole::default(),
            run: None,
            run_commands: std::sync::Arc::from(Vec::new()),
            running: false,
            stop_requested: false,
            card_seen: false,
            seen: None,
            card_removed: false,
            phone_away: None,
            stalls: Vec::new(),
            gave_up: None,
            #[cfg(test)]
            stall_log: Vec::new(),
            slow_said: false,
            filter: transcript::Filter::default(),
            last_presence_check: None,
            scenario_layout: ScenarioLayout::default(),
            #[cfg(test)]
            overflows: Vec::new(),
            settings: kept,
            settings_unreadable: unreadable.is_some(),
            quitting: None,
            pending_open: None,
            may_close: false,
            help: help::HelpState::default(),
            decoders: decoders::DecoderState::default(),
            agent: agent::AgentState::default(),
            phone: phones::PhoneState::new(phones),
            hidden: false,
            asking: 0,
            frames: 0,
            shot_requested: false,
        };
        if let (Some(e), Some(p)) = (unreadable, app.opts.settings.clone()) {
            app.message(format!(
                "The settings could not be read from {}: {}. The defaults are used.",
                p.display(),
                e
            ));
        }
        for o in app.opts.unknown.clone() {
            app.message(format!(
                "{o} isn't an option of {APP_NAME}: the help's Command line options topic lists \
                 them. It was left aside."
            ));
        }
        app.start_decoders();
        app.start_resource_manager();
        if let Some(f) = app.opts.open_file.clone() {
            app.open_path(f);
        }
        match app.opts.show {
            Some(crate::Show::Help) => app.help.open = true,
            Some(crate::Show::About) => app.dialogs.push_back(Dialog::About),
            Some(crate::Show::Approval) if app.opts.demo => app.show_sample_approval(),
            Some(crate::Show::Approval) => app.message(
                "--show approval shows a sample of an agent's approval with --demo only: it was \
                 left aside.",
            ),
            Some(crate::Show::Phones) => app.open_phones(),
            Some(crate::Show::Pairing) if app.opts.demo => app.show_pairing(),
            Some(crate::Show::Pairing) => app.message(
                "--show pairing shows a sample of the pairing's code with --demo only: it was \
                 left aside.",
            ),
            // Once the readers are listed (`refresh_readers`).
            Some(crate::Show::CardInfo) if app.opts.demo => {}
            Some(crate::Show::CardInfo) => app.message(
                "--show card-info shows the demo phone's Card info with --demo only: it was \
                 left aside.",
            ),
            None => {}
        }
        app
    }

    // ----------------------------------------------------------------- helpers

    /// Something the person should know: a warning in the
    /// exchanges, and the status line.
    fn message(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status = text.replace('\n', " ");
        self.transcript.note(Level::Warning, text);
    }

    /// Something that stops what was asked.
    fn alert(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status = text.replace('\n', " ");
        self.transcript.note(Level::Error, text);
    }

    /// Writes to the log file, if one is open. The log is the record of a test, so a write that
    /// fails closes it and says so, rather than leaving a log with lines missing.
    fn log(&mut self, text: &str) {
        let Some(j) = self.log.as_mut() else {
            return;
        };
        if let Err(e) = j.write(text) {
            let path = j.path().display().to_string();
            self.log = None;
            self.alert(format!(
                "Writing to the log file {} failed: {}. The log file was closed; open it again to go on logging.",
                path, e
            ));
        }
    }

    /// "  (12 ms)", to end a log line with how long it took; nothing with `--no-times`.
    fn timed(&self, d: Duration) -> String {
        if self.opts.no_time {
            String::new()
        } else {
            format!("  ({})", time_taken(d))
        }
    }

    /// The connection is closed, or lost: nothing of it stays.
    pub(super) fn closed(&mut self) {
        self.card_open = false;
        self.card_info = None;
        self.card_removed = false;
        self.phone_away = None;
    }

    fn reader_name(&self) -> String {
        self.reader
            .and_then(|i| self.readers.get(i))
            .cloned()
            .unwrap_or_default()
    }

    /// Applies the answers that came back from the reader thread; never waits.
    fn pump(&mut self) {
        for (then, answer) in self.worker.ready() {
            then(self, answer);
        }
    }

    /// Waits for every answer still expected (tests: they check the result of an action).
    #[cfg(test)]
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(5);
        while self.worker.has_pending() && Instant::now() < end {
            if let Some((then, answer)) = self.worker.wait(Duration::from_millis(100)) {
                then(self, answer);
            }
        }
        assert!(
            !self.worker.has_pending(),
            "the reader thread did not answer"
        );
    }

    /// Selects script row `i` and puts its command where it is sent from: the command line for
    /// the card, the CCID escape field for the reader.
    pub(super) fn set_index(&mut self, i: usize) {
        self.index = i;
        if let Some(c) = self.scenario.commands.get(i) {
            match c.target {
                Target::Card => {
                    self.command_text = c.text.clone();
                    self.history_pos = None;
                }
                Target::Reader => self.escape_text = c.text.clone(),
            }
        }
    }

    /// The selected row, when it is a card command and the command line holds it unchanged.
    pub(super) fn current_list_command(&self) -> Option<&Command> {
        self.scenario
            .commands
            .get(self.index)
            .filter(|c| c.target == Target::Card && c.text == self.command_text)
    }

    /// Forgets how the scenario's rows went (a new file, or a new run).
    pub(super) fn reset_row_results(&mut self) {
        self.row_results = vec![None; self.scenario.commands.len()];
    }

    /// No run, no question and no answer awaited: the actions may start.
    fn idle(&self) -> bool {
        !self.running && self.dialogs.is_empty() && !self.worker.busy()
    }

    pub(super) fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.opts.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        // A demo capture shows a run of the scenario given on the command line.
        if self.opts.demo && self.frames == 30 && self.card_open && self.idle() {
            if self.js.is_some() {
                self.start_js_run();
            } else if !self.scenario.commands.is_empty() {
                self.start_run();
            }
        }
        // ...with the first answer that carries data shown in detail, unless the Card info
        // asked is shown there.
        if self.opts.demo && self.frames == 90 && self.opts.show != Some(crate::Show::CardInfo) {
            let first = self
                .transcript
                .entries()
                .find(|e| {
                    matches!(&e.body, transcript::Body::Exchange { reply: Ok(r), .. } if r.len() > 2)
                })
                .map(|e| e.id);
            self.transcript.selected = first;
        }
        ctx.request_repaint();
        if self.frames >= 120 && !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&p.to_srgba_unmultiplied());
            }
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&path);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Closing the window with unsaved changes asks first, before any other dialog (an open
    /// one, About or an agent's approval, waits behind the question).
    /// A run or an agent's call stops too: the person says so first. Then the card is
    /// disconnected as the connection bar says (not reset as the program ends), and the window
    /// closes, after `QUIT_WAIT` at most.
    fn close_asked(&mut self, ctx: &egui::Context) {
        if self.may_close {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            let asked = self.dialogs.iter().any(|d| {
                matches!(
                    d,
                    Dialog::Confirm {
                        what: dialogs::Confirm::QuitDiscarding,
                        ..
                    }
                )
            });
            let busy = self.running || self.agent_busy().is_some();
            if self.quitting.is_some() || asked {
            } else if self.scenario_modified || busy {
                let text = match (self.scenario_modified, busy) {
                    (true, false) => "The script has unsaved changes. Close anyway?",
                    (true, true) => {
                        "The script has unsaved changes, and a run or an agent's call is going \
                         on. Stop it and close anyway?"
                    }
                    (false, _) => "A run or an agent's call is going on. Stop it and close?",
                };
                self.dialogs.push_front(Dialog::Confirm {
                    text: text.into(),
                    what: dialogs::Confirm::QuitDiscarding,
                });
                if self.hidden {
                    // Closed from the taskbar while minimized: the window opens to ask.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                }
            } else {
                self.begin_quit();
            }
        }
        self.wind_down(ctx);
    }

    /// Gives up the waits for a reader of what the reader thread is doing: a command the reader
    /// doesn't answer ends half a second later (`reader::stall`), and the window is free again.
    /// `when` says why, in the note that tells the command the reader left unanswered.
    pub(super) fn give_up_waiting(&mut self, when: &'static str) {
        if let Some(from) = self.worker.pending_since() {
            let last = self.worker.stop_waiting();
            #[cfg(test)]
            let again = self.gave_up == Some((when, from, last));
            self.gave_up = Some((when, from, last));
            // A `.apdu` run gives its wait up each frame until it ends: told once.
            #[cfg(test)]
            if !again {
                let line = format!(
                    "give-up {when:?} at {}: the oldest job pending sent {}, the jobs up to #{last}",
                    self.worker.at(Instant::now()),
                    self.worker.at(from)
                );
                self.stall_log.push(line);
            }
            // The next look at the reader, as soon as the thread is free, tells what is left.
            self.last_presence_check = None;
        }
    }

    /// The window's give-ups and stalls, and the reader thread's jobs, as a test's failure
    /// tells them.
    #[cfg(test)]
    fn stall_timeline(&self) -> String {
        format!(
            "the window (ms from the worker's start):\n  {}\n{}",
            self.stall_log.join("\n  "),
            self.worker.timeline()
        )
    }

    /// A job of the person's that the reader takes long to answer: the status says, once, that
    /// Esc stops waiting.
    fn say_slow(&mut self) {
        let slow = !self.running
            && self.agent_busy().is_none()
            && self
                .worker
                .busy_since()
                .is_some_and(|t| t.elapsed() >= SLOW);
        if slow && !self.slow_said {
            self.slow_said = true;
            self.status = format!(
                "Waiting for {} to answer: Esc stops waiting.",
                self.reader_name()
            );
        } else if !self.worker.busy() {
            self.slow_said = false;
        }
    }

    /// The reader thread failed a job (a panic in the PC/SC layer, say): said in the status
    /// bar, the exchanges and the log, so a run stopped by it leaves a trace.
    pub(super) fn reader_failed(&mut self, e: &crate::worker::WorkerError) {
        self.status = e.to_string();
        self.transcript.note(Level::Error, e.to_string());
        self.log(&format!("{e}\n"));
    }

    /// Closing, once the person agreed: the run and the agent's call stop.
    pub(super) fn begin_quit(&mut self) {
        self.keep_session();
        self.quitting = Some((Instant::now(), false));
        self.cancel_waiting();
        if self.agent_busy().is_some() {
            self.stop_agent();
        }
    }

    /// While closing: the card is disconnected once the reader thread is free, then the window
    /// closes.
    fn wind_down(&mut self, ctx: &egui::Context) {
        let Some((since, asked)) = self.quitting else {
            return;
        };
        let free = !self.running && self.agent_busy().is_none() && !self.worker.busy();
        if free && self.card_open && !asked {
            self.do_disconnect(self.disp);
            self.quitting = Some((since, true));
        }
        let done = free && !self.worker.has_pending() && !self.card_open;
        if done || since.elapsed() >= QUIT_WAIT {
            self.may_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint_after(Duration::from_millis(15));
        }
    }

    /// One frame: the window's work with the frame's keys (`tick`), then the window.
    pub(super) fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.hidden = false;
        let keys = ctx.input(|i| Keys {
            esc: i.key_pressed(egui::Key::Escape),
            f1: i.key_pressed(egui::Key::F1),
            f5: i.key_pressed(egui::Key::F5),
        });
        self.tick(&ctx, keys);
        self.main_window(ui);
        self.help_window(&ctx);
        self.decoders_window(&ctx);
        self.show_dialog(&ctx);
        self.handle_screenshot(&ctx);
    }

    /// A pass that draws nothing: eframe runs no frame for a window that doesn't show
    /// (minimized), only `App::logic`. The window's work goes on there all the same: the
    /// agents' calls are answered, the phones served, the run goes on, a close is asked.
    /// Nothing when the window shows: its frame follows, and does that work.
    pub(super) fn unseen(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().visible()) != Some(false) {
            return;
        }
        self.hidden = true;
        // The keys are the last frame's: none is pressed again.
        self.tick(ctx, Keys::default());
    }

    /// How long a run's pass takes: `share` in a window that shows, `HIDDEN_SHARE` in one that
    /// doesn't.
    pub(super) fn run_share(&self, share: Duration) -> Duration {
        if self.hidden {
            HIDDEN_SHARE
        } else {
            share
        }
    }

    /// A new question for the person (an agent's approval, a phone that asks to pair, their
    /// script's form) flashes the window's taskbar button until they come to it, when the
    /// window isn't in front: minimized, or behind another program. The window stays where it
    /// is. The flashing stops once no question is left.
    fn call_attention(&mut self, ctx: &egui::Context) {
        let asking = self.dialogs.iter().filter(|d| d.asks().is_some()).count();
        if asking > self.asking {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        } else if asking == 0 && self.asking > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Reset,
            ));
        }
        self.asking = asking;
    }

    /// The window's work, in a frame or in a pass that draws nothing: answers from the reader
    /// thread, the agents' calls, the phones, a close asked, the run, the waits and the looks
    /// at the reader, the decoders, then the keys.
    fn tick(&mut self, ctx: &egui::Context, keys: Keys) {
        let Keys { esc, f1, f5 } = keys;
        self.pump();
        self.serve_agents();
        self.phones_tick(ctx);
        self.close_asked(ctx);
        // Esc answers a dialog first, and closes an open list (a combo box's): it stops
        // nothing behind them. Closing stops the run.
        let popup = egui::Popup::is_any_open(ctx);
        let esc = (esc && self.dialogs.is_empty() && !popup) || self.quitting.is_some();
        if self.running {
            if self.js_run.is_some() {
                self.step_js(esc);
                ctx.request_repaint_after(Duration::from_millis(15));
            } else {
                self.step_run(esc);
                ctx.request_repaint();
            }
        } else if esc && self.waiting.is_some() {
            self.cancel_waiting();
        } else if esc && self.agent_busy().is_some() {
            self.stop_agent();
        } else if esc && self.help.open {
            self.help.open = false;
        } else if esc && self.worker.busy() {
            // A command of the person's that the reader doesn't answer: Esc stops waiting.
            self.give_up_waiting("when Esc was pressed");
        }
        self.say_slow();
        if self.waiting.is_some() {
            self.wait_for_card();
            ctx.request_repaint_after(actions::WAIT_POLL);
        } else if self.service && self.reader.is_some() {
            // During a run too: a card that leaves while a form waits on the person is told.
            self.watch_reader();
            ctx.request_repaint_after(actions::WATCH_POLL);
        }
        if self.worker.has_pending() {
            // Look again soon for the reader thread's answer.
            ctx.request_repaint_after(Duration::from_millis(15));
        }
        self.feed_decoders();
        if self.decoders_busy() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if f1 && self.dialogs.is_empty() {
            self.toggle_help();
        }
        if f5 && self.idle() {
            if self.js.is_some() {
                self.start_js_run();
            } else if !self.scenario.commands.is_empty() {
                self.start_run();
            }
        }
        if self.js.is_some() {
            self.reload_js_if_saved();
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        self.call_attention(ctx);
    }
}

impl eframe::App for ApduStudio {
    /// Before each frame, and alone for a window that doesn't show (minimized): its work goes
    /// on there (`unseen`).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.unseen(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

// The reader module's choices, in the order the views show them (with their `label`).
pub(super) const SHARES: [Share; 3] = [Share::Shared, Share::Exclusive, Share::Direct];
pub(super) const PROTOS: [Proto; 3] = [Proto::T0, Proto::T1, Proto::Any];
pub(super) const DISPS: [Disp; 4] = [Disp::PowerDown, Disp::Reset, Disp::Leave, Disp::Eject];
