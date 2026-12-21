// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The registered decoders in the window: every exchange of the list goes to them, in order,
//! with the connections that start a card's context again; their trees come back to the
//! exchange, for the detail. The Decoders window chooses them (`decoders` in the settings).

use egui::{Align, Layout, RichText, Ui};

use super::transcript::{Body, Channel, Decoded, Level};
use super::widgets::{folder_line, Palette, ADD_FOLDER};
use super::ApduStudio;
use crate::js::decoders::{self, Decoders, Job, Out, Status};
use crate::scenario::Target;
use std::path::{Path, PathBuf};

/// The Decoders window's button for a module: "Add..." alone looked like the library folders'.
const ADD_DECODER: &str = "Add decoder...";

/// The registered decoders of the window.
#[derive(Default)]
pub(super) struct DecoderState {
    pub(super) running: Option<Decoders>,
    /// Each one's name, and why it can't decode, once loaded.
    pub(super) status: Vec<Status>,
    /// The id of the first entry of the list not yet sent to them.
    seen: u64,
    /// The reader of the last connection sent.
    reader: String,
    /// Exchanges sent and not yet decoded: the window looks again soon.
    pending: usize,
    /// The Decoders window is open.
    pub(super) open: bool,
}

impl ApduStudio {
    /// Starts the decoders of the settings again (the list changed, or their files did): the
    /// exchanges already in the list are decoded again.
    pub(super) fn start_decoders(&mut self) {
        let d = &mut self.decoders;
        d.running = None;
        d.status.clear();
        d.seen = 0;
        d.reader = String::new();
        d.pending = 0;
        self.transcript.forget_decoders();
        if self.settings.decoders.is_empty() {
            return;
        }
        d.running = Some(Decoders::start(
            self.settings.decoders.clone(),
            self.settings.libraries.clone(),
        ));
    }

    /// Sends the new exchanges to the decoders, and takes their trees back.
    pub(super) fn feed_decoders(&mut self) {
        let Some(running) = self.decoders.running.as_ref() else {
            return;
        };
        let current = self.reader_name();
        let seen = self.decoders.seen;
        for e in self.transcript.entries().filter(|e| e.id >= seen) {
            match &e.body {
                Body::Note { atrs, .. } if self.transcript.is_connection(e.id) => {
                    let (reader, atr) = atrs
                        .first()
                        .cloned()
                        .unwrap_or_else(|| (current.clone(), Vec::new()));
                    self.decoders.reader = reader.clone();
                    running.send(Job::Connected { reader, atr });
                }
                // A script's other readers: their decoders' states start, the connected
                // card's stays.
                Body::Note { atrs, .. } if self.transcript.is_other_readers(e.id) => {
                    for (reader, atr) in atrs {
                        running.send(Job::Connected {
                            reader: reader.clone(),
                            atr: atr.clone(),
                        });
                    }
                }
                Body::Exchange {
                    channel,
                    sent,
                    reply: Ok(r),
                    via,
                    ..
                } => {
                    if self.decoders.reader.is_empty() {
                        self.decoders.reader = current.clone();
                    }
                    let reader = match via {
                        Some(v) => v.reader.clone(),
                        None => self.decoders.reader.clone(),
                    };
                    running.send(Job::Exchange {
                        id: e.id,
                        reader,
                        target: match channel {
                            Channel::Card => Target::Card,
                            Channel::Escape => Target::Reader,
                        },
                        command: sent.clone(),
                        reply: r.clone(),
                    });
                    self.decoders.pending += 1;
                }
                _ => {}
            }
        }
        self.decoders.seen = self.transcript.next_id();
        let mut outs = Vec::new();
        while let Ok(o) = running.results.try_recv() {
            outs.push(o);
        }
        for o in outs {
            match o {
                Out::Loaded(status) => {
                    if let Some(s) = status.iter().find(|s| s.error.is_some()) {
                        self.status = format!(
                            "The decoder {} can't decode: {}",
                            s.name,
                            s.error.as_deref().unwrap_or_default()
                        );
                    }
                    self.decoders.status = status;
                }
                Out::Decoded { id, trees } => {
                    self.decoders.pending = self.decoders.pending.saturating_sub(1);
                    for t in trees {
                        self.transcript.add_decoded(
                            id,
                            Decoded {
                                by: t.by,
                                source: t.source,
                                tree: t.tree,
                            },
                        );
                    }
                }
                Out::Message { by, note, text } => {
                    let level = match note {
                        crate::js::host::Note::Warn => Level::Warning,
                        crate::js::host::Note::Error => Level::Error,
                        _ => Level::Info,
                    };
                    self.transcript.note(level, format!("{by}: {text}"));
                }
            }
        }
    }

    /// The decoders are busy: the window looks again soon for their trees.
    pub(super) fn decoders_busy(&self) -> bool {
        let d = &self.decoders;
        d.running.is_some() && (d.pending > 0 || d.status.is_empty())
    }

    /// Adds a decoder, chosen among the JavaScript files.
    pub(super) fn add_decoder(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title("A JavaScript module that exports decode(exchange, context)")
            .add_filter("JavaScript", &["js", "mjs"]);
        // Where the decoders are: the last one's folder, else the libraries', else the script's.
        let last = self.settings.decoders.last().map(PathBuf::from);
        let dir = last
            .as_deref()
            .and_then(Path::parent)
            .filter(|d| d.is_dir())
            .or_else(|| self.settings.libraries.first().map(Path::new))
            .or_else(|| self.file.as_deref().and_then(Path::parent));
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        let Some(file) = dlg.pick_file() else {
            return;
        };
        let module = file.display().to_string();
        if !self.settings.decoders.contains(&module) {
            self.settings.decoders.push(module);
            self.keep_settings("The decoders");
            self.start_decoders();
        }
    }

    pub(super) fn remove_decoder(&mut self, i: usize) {
        if i < self.settings.decoders.len() {
            self.settings.decoders.remove(i);
            self.keep_settings("The decoders");
            self.start_decoders();
        }
    }

    /// The Decoders button of the exchanges: says how many there are, and whether one fails.
    pub(super) fn decoders_button(&mut self, ui: &mut Ui, p: &Palette) {
        let n = self.settings.decoders.len();
        let failing = self.decoders.status.iter().any(|s| s.error.is_some());
        let label = if n == 0 {
            RichText::new("Decoders")
        } else if failing {
            RichText::new(format!("Decoders ({n})")).color(p.err)
        } else {
            RichText::new(format!("Decoders ({n})"))
        };
        if ui
            .button(label)
            .on_hover_text(
                "JavaScript modules that decode every exchange, also those typed by hand: \
                 their trees show in the detail",
            )
            .clicked()
        {
            self.decoders.open = !self.decoders.open;
        }
    }

    /// The Decoders window: the registered decoders, whether each loaded, Add, Remove and
    /// Reload.
    pub(super) fn decoders_window(&mut self, ctx: &egui::Context) {
        if !self.decoders.open {
            return;
        }
        let p = &Palette::of(ctx);
        let mut open = true;
        let mut add = false;
        let mut reload = false;
        let mut remove = None;
        let (mut add_folder, mut clear_folders) = (false, false);
        let idle = self.idle();
        let modules = self.settings.decoders.clone();
        let libraries = self.settings.libraries.clone();
        let status = self.decoders.status.clone();
        // The list and the folders scroll within the screen: the window grew past it.
        let most = (ctx.content_rect().height() - 220.0).max(120.0);
        egui::Window::new("Decoders")
            .id(egui::Id::new("decoders"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label(
                    "Each one reads every exchange, also those typed by hand or sent by a script, \
                     and its tree shows in the detail. A decoder is a JavaScript module that \
                     exports decode(exchange, context).",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    add = ui
                        .button(ADD_DECODER)
                        .on_hover_text("A JavaScript module to decode the exchanges with")
                        .clicked();
                    reload = ui
                        .add_enabled(!modules.is_empty(), egui::Button::new("Reload"))
                        .on_hover_text("Reads the decoders again, after they were edited, and decodes the exchanges again")
                        .clicked();
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("decoders")
                    .max_height(most)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if modules.is_empty() {
                            ui.label(RichText::new("None").color(p.weak));
                        }
                        // A decoder a line, its error under it across the window: in a grid's
                        // middle column, a long name left it a few letters a line.
                        for (i, m) in modules.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("Remove").clicked() {
                                        remove = Some(i);
                                    }
                                    let (said, color) = match status.get(i) {
                                        None => ("Loading...", p.weak),
                                        Some(Status { error: None, .. }) => ("Ready", p.ok),
                                        Some(Status { error: Some(_), .. }) => ("Failed", p.err),
                                    };
                                    ui.label(RichText::new(said).color(color));
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(decoders::name_of(m)).strong(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(m);
                                    });
                                });
                            });
                            if let Some(Status { error: Some(e), .. }) = status.get(i) {
                                ui.label(RichText::new(e).color(p.err));
                                ui.label(
                                    RichText::new("Fix the module, then Reload.").color(p.weak),
                                );
                                ui.add_space(4.0);
                            }
                        }
                        // Decoders, the console and scripts import from them: set here too,
                        // without a script open.
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Library folders").color(p.weak));
                            add_folder = ui
                                .add_enabled(idle, egui::Button::new(ADD_FOLDER).small())
                                .clicked();
                            clear_folders = ui
                                .add_enabled(
                                    idle && !libraries.is_empty(),
                                    egui::Button::new("Clear").small(),
                                )
                                .clicked();
                        });
                        if libraries.is_empty() {
                            ui.label(
                                RichText::new("None: a decoder names its module by its path")
                                    .color(p.weak),
                            );
                        }
                        for l in &libraries {
                            folder_line(ui, l);
                        }
                    });
            });
        self.decoders.open = open;
        let folders = self.settings.libraries.clone();
        if add_folder {
            self.add_library();
        }
        if clear_folders {
            self.clear_libraries();
        }
        // A decoder named by its place in a library folder is found there.
        if self.settings.libraries != folders && !self.settings.decoders.is_empty() {
            self.start_decoders();
        }
        if add {
            self.add_decoder();
        }
        if reload {
            self.start_decoders();
        }
        if let Some(i) = remove {
            self.remove_decoder(i);
        }
    }
}
