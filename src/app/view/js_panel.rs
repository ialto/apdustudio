// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The Script panel of a JavaScript script: what it is, its readers, parameters and steps.

use super::*;

impl ApduStudio {
    /// A JavaScript script: its description, parameters, library folders, and the steps of
    /// its run. It is edited in the developer's editor.
    pub(super) fn js_panel(&mut self, ui: &mut Ui, p: &Palette, idle: bool) {
        let Some(js) = self.js.as_ref() else {
            return;
        };
        let description = if js.meta.description.is_empty() {
            "JavaScript script".to_string()
        } else {
            js.meta.description.clone()
        };
        let error = js.error.clone();
        // A parameter's label, what it takes, and its default: in monospace when it is hex.
        let fields: Vec<(String, String, Option<RichText>)> = js
            .fields
            .iter()
            .map(|f| {
                let default = f.default.clone().filter(|d| !d.is_empty()).map(|d| {
                    let d = RichText::new(d).color(p.weak);
                    if matches!(f.kind, crate::js::host::Kind::Hex { .. }) {
                        d.monospace()
                    } else {
                        d
                    }
                });
                (f.label.clone(), f.hint(), default)
            })
            .collect();
        // meta.readers: the first is the connected card; the others are chosen at Run.
        let connected = self.reader_name();
        let readers: Vec<(String, String)> = js
            .meta
            .readers
            .iter()
            .enumerate()
            .map(|(i, alias)| {
                let what = if i == 0 {
                    if connected.is_empty() {
                        "the connected card".to_string()
                    } else {
                        format!("the connected card ({connected})")
                    }
                } else {
                    match self.chosen_reader(alias) {
                        Some(r) => format!("{r}, chosen at Run"),
                        None => "chosen at Run".to_string(),
                    }
                };
                (alias.clone(), what)
            })
            .collect();
        let steps = js.steps.clone();
        let progress = js.progress.clone();
        let failure = js.failure.clone();
        let libraries = self.settings.libraries.clone();
        let found = js.editor.clone();
        let mut open = false;
        let mut reload = false;
        let mut add = false;
        let mut clear = false;
        let mut choose = false;
        let mut by_default = false;
        Frame::new()
            .fill(p.field)
            .stroke(Stroke::new(1.0, p.border))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(ui.available_height() - 4.0);
                // What the script is scrolls above its steps, within the pane: taller, it ran
                // past the pane's bottom.
                let most = (ui.available_height() - 110.0).max(60.0);
                egui::ScrollArea::vertical()
                    .id_salt("js_panel")
                    .max_height(most)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.label(RichText::new(description).strong());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let editor = &found.editor;
                            let at = match (&failure, editor.goes_to_lines()) {
                                (Some(_), true) => ", at the place its last run stopped".to_string(),
                                (Some(l), false) => format!(
                                    ". {} doesn't go to a line: the last run stopped at line {}, column {}",
                                    editor.name, l.line, l.column
                                ),
                                (None, _) => String::new(),
                            };
                            open = ui
                                .button(format!("Open in {}", editor.name))
                                .on_hover_text(format!(
                                    "Opens the script in {}{at}. ApduStudio reads it again when it is saved.",
                                    editor.name
                                ))
                                .clicked();
                            reload = ui.add_enabled(idle, egui::Button::new("Reload")).clicked();
                        });
                        if let Some(e) = &error {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("It can't run: {e}")).color(p.err));
                        }
                        if let Some(l) = &failure {
                            ui.add_space(4.0);
                            let name = l.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            ui.label(RichText::new(format!("The last run stopped at {name}:{}:{}", l.line, l.column)).color(p.err));
                        }
                        if !readers.is_empty() {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Readers").color(p.weak));
                            egui::Grid::new("js_readers").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                                for (alias, what) in &readers {
                                    ui.label(alias);
                                    ui.label(RichText::new(what).color(p.weak));
                                    ui.end_row();
                                }
                            });
                        }
                        ui.add_space(8.0);
                        ui.label(RichText::new("Parameters").color(p.weak));
                        if fields.is_empty() {
                            ui.label(RichText::new("None").color(p.weak));
                        }
                        egui::Grid::new("js_params").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                            for (label, what, default) in &fields {
                                ui.label(label);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.label(RichText::new(what).color(p.weak));
                                    if let Some(d) = default {
                                        ui.label(RichText::new(", default ").color(p.weak));
                                        ui.label(d.clone());
                                    }
                                });
                                ui.end_row();
                            }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Library folders").color(p.weak));
                            add = ui.add_enabled(idle, egui::Button::new(ADD_FOLDER).small()).clicked();
                            clear = ui
                                .add_enabled(idle && !libraries.is_empty(), egui::Button::new("Clear").small())
                                .clicked();
                        });
                        if libraries.is_empty() {
                            ui.label(RichText::new("None: a script imports its own files (\"./name.js\")").color(p.weak));
                        }
                        for l in &libraries {
                            folder_line(ui, l);
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Editor").color(p.weak));
                            choose = ui
                                .add_enabled(idle, egui::Button::new("Choose...").small())
                                .on_hover_text("The program scripts open in")
                                .clicked();
                            by_default = ui
                                .add_enabled(
                                    idle && (found.chosen || found.missing.is_some()),
                                    egui::Button::new("Default").small(),
                                )
                                .on_hover_text(crate::app::editor::default_name())
                                .clicked();
                        });
                        if let Some(m) = &found.missing {
                            ui.label(
                                RichText::new(format!("{} is missing: {} is used instead", m.display(), found.editor.name))
                                    .color(p.err),
                            );
                        }
                        if found.chosen {
                            ui.label(RichText::new(found.editor.shown()).monospace());
                        } else {
                            ui.label(
                                RichText::new(format!("Default: {}, {}", found.editor.name, found.editor.shown()))
                                    .color(p.weak),
                            );
                        }
                    });
                ui.add_space(8.0);
                ui.label(RichText::new("Steps").color(p.weak));
                if let Some((done, total, text)) = &progress {
                    let f = if *total > 0.0 { (done / total).clamp(0.0, 1.0) as f32 } else { 0.0 };
                    let pct = (f * 100.0).round();
                    let label = if text.is_empty() {
                        format!("{pct}%")
                    } else {
                        format!("{text}, {pct}%")
                    };
                    // The bar's track takes the border's colour: the field's would hide it.
                    ui.scope(|ui| {
                        ui.visuals_mut().extreme_bg_color = p.border;
                        ui.add(egui::ProgressBar::new(f).text(label));
                    });
                }
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (i, s) in steps.iter().enumerate() {
                            ui.label(format!("{}. {s}", i + 1));
                        }
                    });
            });
        if open {
            self.open_in_editor();
        }
        if reload {
            if let Some(path) = self.js.as_ref().map(|j| j.path.clone()) {
                self.open_js(path);
            }
        }
        if add {
            self.add_library();
        }
        if clear {
            self.clear_libraries();
        }
        if choose {
            self.choose_editor();
        }
        if by_default {
            self.default_editor();
        }
    }
}
