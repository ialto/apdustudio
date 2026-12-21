// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

#![windows_subsystem = "windows"]

use std::path::PathBuf;

use apdu_studio::{app, demo, icon, reader, settings, Options, Show};

/// A buffer size from the command line: 1000 to 65536 bytes.
fn buffer_size(v: Option<&String>) -> Option<usize> {
    let n: usize = v?.trim().parse().ok()?;
    (1000..=65536).contains(&n).then_some(n)
}

/// Reads the command line. Unknown options are left aside: the window has no console to say so.
fn parse_args() -> Options {
    let mut o = Options {
        expert: false,
        no_time: false,
        command_buffer: 65536,
        response_buffer: 65536,
        screenshot: None,
        demo: false,
        theme: None,
        open_file: None,
        show: None,
        settings: settings::default_path(),
        stack: true,
        unknown: Vec::new(),
        run_share: std::time::Duration::from_millis(8),
    };
    // An argument that isn't text (a file name on Linux, say) is read as well as it can be.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let value = args.get(i + 1);
        match a.as_str() {
            "--expert" => o.expert = true,
            "--no-times" => o.no_time = true,
            "--demo" => o.demo = true,
            "--command-buffer" => {
                o.command_buffer = buffer_size(value).unwrap_or(o.command_buffer);
                i += 1;
            }
            "--response-buffer" => {
                o.response_buffer = buffer_size(value).unwrap_or(o.response_buffer);
                i += 1;
            }
            "--screenshot" => {
                o.screenshot = value.map(PathBuf::from);
                i += 1;
            }
            "--theme" => {
                o.theme = match value.map(String::as_str) {
                    Some("light") => Some(egui::Theme::Light),
                    Some("dark") => Some(egui::Theme::Dark),
                    _ => None,
                };
                i += 1;
            }
            "--show" => {
                o.show = match value.map(String::as_str) {
                    Some("help") => Some(Show::Help),
                    Some("about") => Some(Show::About),
                    Some("approval") => Some(Show::Approval),
                    Some("phones") => Some(Show::Phones),
                    Some("pairing") => Some(Show::Pairing),
                    Some("card-info") => Some(Show::CardInfo),
                    _ => None,
                };
                i += 1;
            }
            // No console to print them in: the help and About say them.
            "--help" | "-h" | "/?" => o.show = Some(Show::Help),
            "--version" | "-V" => o.show = Some(Show::About),
            file if !file.starts_with('-') => o.open_file = Some(PathBuf::from(file)),
            unknown => o.unknown.push(unknown.to_string()),
        }
        i += 1;
    }
    o
}

/// A panic on the window's thread ends the program, which has no console: it leaves a report
/// in the settings' folder and says so in a message box. The other threads' panics are caught
/// and shown in the window.
fn report_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        if std::thread::current().name() != Some("main") {
            return;
        }
        let what = match info.payload().downcast_ref::<&str>() {
            Some(s) => (*s).to_string(),
            None => info
                .payload()
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_else(|| "a panic".into()),
        };
        let at = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let folder = settings::default_path()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(std::env::temp_dir);
        let file = folder.join("ApduStudio-crash.txt");
        let report = format!(
            "{} {} stopped on an internal error{at}:\n{what}\n\n{}\n",
            app::APP_NAME,
            app::APP_VERSION,
            std::backtrace::Backtrace::force_capture()
        );
        let _ = std::fs::create_dir_all(&folder);
        let kept = std::fs::write(&file, report).is_ok();
        let mut text = format!(
            "{} stopped on an internal error: {what}{at}.",
            app::APP_NAME
        );
        if kept {
            text.push_str(&format!("\n\nThe details are in {}.", file.display()));
        }
        text.push_str("\n\nPlease report it: https://github.com/ialto/apdustudio/issues");
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(app::APP_NAME)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }));
}

fn main() -> eframe::Result<()> {
    report_panics();
    let opts = parse_args();
    // The version is in the title, so it shows in the taskbar and in screenshots.
    let name = format!("{} {}", app::APP_NAME, app::APP_VERSION);
    let title = if opts.demo {
        format!("{} (demo: simulated readers)", name)
    } else {
        name
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(app::WINDOW_SIZE)
        .with_min_inner_size(app::MIN_WINDOW_SIZE);
    // The title bar's and taskbar's icon (the Dock's on macOS).
    if let Some((rgba, width, height)) = icon::rgba() {
        viewport = viewport.with_icon(std::sync::Arc::new(egui::IconData {
            rgba,
            width,
            height,
        }));
    }
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // The phones, after PC/SC's readers: the paired ones while the window listens for them,
    // the simulated one with --demo.
    let phones = reader::phone::Phones::default();
    let opener = if opts.demo {
        demo::opener(&phones)
    } else {
        reader::phone::opener(reader::PcscSystem::raw_opener(), phones.clone())
    };
    eframe::run_native(
        app::APP_NAME,
        native,
        Box::new(move |cc| Ok(Box::new(app::ApduStudio::new(cc, opts, opener, phones)))),
    )
}
