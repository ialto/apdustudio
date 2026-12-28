// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The window's behaviour against a fake reader: no hardware needed. The last tests draw the
//! window headless, to check it lays out without panicking in both themes.

use super::transcript::{Body, Level, Verdict};
use super::*;
use crate::card;
use crate::journal::Journal;
use crate::reader::fake::{FakeCard, FakeReader, FakeSystem, Sent};
use crate::reader::{self, Disp, Error, Proto, Protocol, Share};
use crate::runner;
use crate::scenario::{self, Scenario};

const READER: &str = "Test Reader 0";
const ATR: [u8; 4] = [0x3B, 0x02, 0x14, 0x50];
const SELECT: [u8; 7] = [0x00, 0xA4, 0x00, 0x00, 0x02, 0x7F, 0x10];
const CHALLENGE: [u8; 5] = [0x00, 0x84, 0x00, 0x00, 0x08];

fn opts() -> Options {
    Options {
        expert: false,
        no_time: true,
        command_buffer: 65536,
        response_buffer: 65536,
        screenshot: None,
        demo: false,
        theme: None,
        open_file: None,
        show: None,
        // Nothing kept: tests never touch the person's settings.
        settings: None,
        stack: false,
        unknown: Vec::new(),
        run_share: Duration::ZERO,
    }
}

fn app_with(f: &FakeSystem) -> ApduStudio {
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a
}

/// A script from its lines after the header.
fn script(body: &str) -> Scenario {
    scenario::parse(&format!(
        "{} {}\n{body}",
        scenario::HEADER,
        scenario::VERSION
    ))
    .expect("a valid script")
}

fn connected(f: &FakeSystem) -> ApduStudio {
    let mut a = app_with(f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    a
}

/// What the person was told: warnings and errors in the exchanges.
fn messages(a: &ApduStudio) -> Vec<String> {
    let mut m = a.transcript.notes(Level::Warning);
    m.extend(a.transcript.notes(Level::Error));
    m
}

fn last_note(a: &ApduStudio) -> String {
    a.transcript
        .notes(Level::Info)
        .last()
        .cloned()
        .unwrap_or_default()
}

/// A reading told as a line and a tree (Card info, Reader info, Card state, Readers' state): the
/// line, then its detail as copied, each line's columns made one space.
fn last_reading(a: &ApduStudio) -> String {
    let e = a.transcript.entries().last().expect("a note");
    let detail = super::detail::detail_text(e);
    let flat: Vec<String> = detail
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    format!("{}\n{}", last_note(a), flat.join("\n"))
}

/// The last exchange's answer (or error) and verdict.
fn last_reply(a: &ApduStudio) -> Option<(Result<Vec<u8>, String>, Verdict)> {
    match a.transcript.last_exchange() {
        Some(Body::Exchange { reply, verdict, .. }) => Some((reply.clone(), verdict.clone())),
        _ => None,
    }
}

/// Waits until `n` commands reached the reader, answered or not: the last is on its way.
fn on_its_way(f: &FakeSystem, n: usize) {
    let end = Instant::now() + Duration::from_secs(5);
    while f.begun() < n {
        assert!(Instant::now() < end, "the command never reached the reader");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn transmits(f: &FakeSystem) -> usize {
    f.sent()
        .iter()
        .filter(|s| matches!(s, Sent::Transmit(_)))
        .count()
}

fn run_to_end(a: &mut ApduStudio) {
    a.start_run();
    a.settle();
    for _ in 0..100 {
        if !a.running {
            break;
        }
        a.step_run(false);
        a.settle();
    }
    assert!(!a.running, "the run never finished");
}

#[test]
fn a_stopped_service_is_reported_with_its_code() {
    let f = FakeSystem::default();
    f.state.lock().unwrap().open_error = Some(Error::NoService);
    let a = app_with(&f);
    assert!(!a.service);
    assert_eq!(
        a.status,
        "Can't reach the smart card service: The smart card service isn't running (SCARD_E_NO_SERVICE, 0x8010001D)"
    );
    assert_eq!(messages(&a), vec![a.status.clone()]);
}

#[test]
fn no_reader_is_reported() {
    let mut a = app_with(&FakeSystem::default());
    assert!(a.readers.is_empty());
    assert_eq!(
        a.status,
        "No smart card reader found. Plug one in, then Refresh."
    );
    // The top line says what to do, rather than "No card connected".
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        assert!(
            drawn.contains("\nNo reader: plug one in, or use a phone (Phones...)\n"),
            "{drawn}"
        );
    }
}

/// Without the smart card service, the share and protocol selectors are dimmed as Connect is.
#[test]
fn the_selectors_are_dimmed_without_the_service() {
    let f = FakeSystem::default();
    f.state.lock().unwrap().open_error = Some(Error::NoService);
    let mut a = app_with(&f);
    assert!(!a.service);
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let out = d.last.as_ref().unwrap();
    let update = out.platform_output.accesskit_update.as_ref().unwrap();
    for name in ["Shared", "Exclusive", "T0 | T1"] {
        let nodes: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
            .collect();
        assert!(!nodes.is_empty(), "{name}");
        assert!(
            nodes.iter().all(|(_, n)| n.is_disabled()),
            "{name} is dimmed"
        );
    }
}

/// Start log on a file that exists asks with answers that say what they do: Add to it, Start
/// again, Cancel. Start again empties the file.
#[test]
fn the_log_question_s_answers_say_what_they_do() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    let path = std::env::temp_dir().join(format!("apdustudio-log-q-{}.log", std::process::id()));
    std::fs::write(&path, "an earlier session\n").unwrap();
    a.log_path = path.clone();
    a.do_toggle_log();
    assert!(a.log.is_none(), "it asks first");
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    assert_eq!(
        d.find(&format!(
            "{} already exists. Add to it, or start it again?",
            path.display()
        ))
        .len(),
        1
    );
    for answer in ["Add to it", "Cancel"] {
        assert_eq!(d.find(answer).len(), 1, "{answer}");
    }
    let again = d.find("Start again");
    assert_eq!(again.len(), 1);
    d.click(&mut a, again[0].center());
    assert!(a.log.is_some(), "logging: {}", a.status);
    a.log = None;
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(!kept.contains("an earlier session"), "{kept}");
    let _ = std::fs::remove_file(&path);
}

/// A script row's expected answer is in monospace, its middle cut when long. Beside the
/// description, neither always gives way: the shorter keeps its whole width, two long ones
/// share the line.
#[test]
fn a_long_expected_answer_leaves_room_for_the_description() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a.scenario =
        scenario::parse(include_str!("../../examples/demo.apdu")).expect("the demo script");
    a.reset_row_results();
    // The long answer, as the row shows it.
    let shown = |drawn: &str| -> String {
        drawn
            .lines()
            .find(|l| l.starts_with("6F ") && l.contains(" … ") && l.ends_with("90 00"))
            .unwrap_or_else(|| panic!("the expected answer cut in its middle: {drawn}"))
            .to_string()
    };
    let mut beside_short = String::new();
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        beside_short = shown(&drawn);
        assert!(
            drawn.contains("\nSelect the application\n"),
            "a short description whole: {drawn}"
        );
        assert!(drawn.contains("\n90 00\n"), "a short one whole: {drawn}");
    }
    // A long description beside a short answer, then beside a long one.
    let long = "Read the first record of the counter's file, with the length it gives";
    a.scenario = script(&format!(
        "step: {long}\ncard: 00 B2 01 0C 00\nexpect: 90 00\nstep: {long}\ncard: 00 B2 01 0C \
         00\nexpect: 6F ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? 90 00\n"
    ));
    a.reset_row_results();
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        assert!(
            drawn.contains("\n90 00\n"),
            "the short answer whole: {drawn}"
        );
        let beside_long = shown(&drawn);
        assert!(
            beside_long.len() < beside_short.len(),
            "a long description takes half the line: {beside_long:?}, {beside_short:?}"
        );
    }
}

/// A long message on the status line shows its first sentence and where the rest is, when the
/// exchanges hold it whole.
#[test]
fn a_long_message_on_the_status_line_says_where_the_rest_is() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    let first = "The reader stopped answering, and the command didn't reach the card.";
    a.message(format!(
        "{first} Check the reader's cable, plug it in again, then Refresh to list it again, \
         choose it in the list of readers, and Connect to the card with the same sharing and \
         protocol as before, which the settings keep."
    ));
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        assert!(
            drawn.contains(&format!("\n{first} (see the exchanges)\n")),
            "{drawn}"
        );
    }
    // A short one shows whole.
    a.message("Done. Nothing else.");
    let drawn = draw_at(&mut a, false, 2, MIN_WINDOW_SIZE);
    assert!(drawn.contains("\nDone. Nothing else.\n"), "{drawn}");
}

#[test]
fn the_first_reader_is_selected_at_start() {
    let a = app_with(&FakeSystem::with_card(READER, &ATR));
    assert_eq!(a.reader, Some(0));
    assert!(a.status.contains(READER), "{}", a.status);
}

#[test]
fn connecting_shows_the_atr_and_protocol() {
    let f = FakeSystem::with_card(READER, &ATR);
    let a = connected(&f);
    let info = a.card_info.clone().expect("connection shown");
    assert_eq!(info.atr, ATR.to_vec());
    assert_eq!(info.protocol, "T1");
    assert_eq!(info.share, Share::Shared);
    assert!(last_note(&a).contains("protocol T1"), "{}", last_note(&a));
    assert!(
        last_note(&a).contains("ATR 3B 02 14 50"),
        "{}",
        last_note(&a)
    );
    assert_eq!(
        f.sent(),
        vec![Sent::Connect {
            reader: READER.into(),
            share: Share::Shared,
            proto: Proto::Any
        }]
    );
}

#[test]
fn an_empty_reader_waits_for_a_card_then_connects() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.set_card(None);
    let mut a = app_with(&f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert_eq!(a.waiting, Some((Share::Shared, Proto::Any)));
    assert!(!a.card_open);
    a.wait_for_card();
    a.settle();
    a.wait_for_card();
    assert!(!a.card_open, "no card yet");
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    a.last_presence_check = None;
    a.wait_for_card();
    a.settle();
    a.wait_for_card();
    a.settle();
    assert!(a.card_open, "{}", a.status);
    assert_eq!(a.waiting, None);
}

/// The card poll runs in the background: the controls, which follow `idle`, don't grey out four
/// times a second while waiting.
#[test]
fn waiting_for_a_card_keeps_the_window_idle() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.set_card(None);
    let mut a = app_with(&f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.waiting.is_some());
    for _ in 0..5 {
        a.last_presence_check = None;
        a.wait_for_card();
        assert!(a.worker.has_pending(), "a poll went out");
        assert!(a.idle(), "a poll doesn't make the window busy");
        a.settle();
        assert!(a.idle());
    }
    assert!(a.waiting.is_some(), "still waiting: no card");
    // A poll is never stacked behind another job.
    a.last_presence_check = None;
    a.wait_for_card();
    let before = f.sent().len();
    a.last_presence_check = None;
    a.wait_for_card();
    a.settle();
    assert_eq!(
        f.sent().len(),
        before,
        "the reader states aren't 'sent' commands"
    );
}

#[test]
fn a_card_taken_out_and_put_back_is_noted_and_reconnect_is_offered() {
    fn look(a: &mut ApduStudio) {
        a.last_presence_check = None;
        a.watch_reader();
        assert!(a.idle(), "a look doesn't make the window busy");
        a.settle();
    }
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    look(&mut a);
    let n = a.transcript.len();
    look(&mut a);
    assert_eq!(a.transcript.len(), n, "nothing changed: nothing noted");
    f.set_card(None);
    look(&mut a);
    assert_eq!(last_note(&a), format!("Card removed from {READER}"));
    assert!(a.card_open && a.card_removed);
    assert!(a.status.contains("Reconnect"), "{}", a.status);
    look(&mut a);
    assert_eq!(a.transcript.len(), n + 1, "noted once");
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    look(&mut a);
    assert_eq!(
        last_note(&a),
        format!("Card inserted in {READER}\nATR 3B 02 14 50")
    );
    assert!(a
        .transcript
        .entries()
        .last()
        .is_some_and(|e| e.body.has_detail()));
    a.do_reconnect();
    a.settle();
    assert!(!a.card_removed);
    assert!(
        last_note(&a).starts_with("Connected to"),
        "{}",
        last_note(&a)
    );
    let connects = f
        .sent()
        .iter()
        .filter(|s| matches!(s, Sent::Connect { .. }))
        .count();
    assert_eq!(connects, 2);
}

#[test]
fn without_a_connection_insertion_and_removal_are_still_noted() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.last_presence_check = None;
    a.watch_reader();
    a.settle();
    f.set_card(None);
    a.last_presence_check = None;
    a.watch_reader();
    a.settle();
    assert_eq!(last_note(&a), format!("Card removed from {READER}"));
    assert!(!a.card_removed, "nothing was connected");
}

#[test]
fn waiting_can_be_cancelled() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.set_card(None);
    let mut a = app_with(&f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    a.cancel_waiting();
    assert_eq!(a.waiting, None);
    assert_eq!(a.status, "Stopped waiting for a card.");
}

#[test]
fn transmit_sends_the_apdu_and_shows_the_answer() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.command_text = "00 A4 00 00 02 7F 10".into();
    a.do_transmit();
    a.settle();
    assert_eq!(f.sent().last(), Some(&Sent::Transmit(SELECT.to_vec())));
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
}

#[test]
fn following_61xx_shows_every_command_and_checks_the_whole_answer() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x61, 0x02]);
    f.answer(&[0x00, 0xC0, 0x00, 0x00, 0x02], &[0x6F, 0x00, 0x90, 0x00]);
    let mut a = connected(&f);
    a.set_follow_up(true);
    assert!(a.settings.follow_up);
    a.scenario = script("step: select\ncard: 00A40000027F10\nexpect: 6F009000\n");
    a.reset_row_results();
    a.set_index(0);
    a.do_transmit();
    a.settle();
    let sent: Vec<Sent> = f.sent().into_iter().rev().take(2).collect();
    assert_eq!(
        sent,
        vec![
            Sent::Transmit(vec![0x00, 0xC0, 0x00, 0x00, 0x02]),
            Sent::Transmit(SELECT.to_vec())
        ]
    );
    // The two exchanges, the verdict on the last, then the whole answer as a note to decode.
    let bodies: Vec<Body> = a
        .transcript
        .entries()
        .rev()
        .take(3)
        .map(|e| e.body.clone())
        .collect();
    let Body::Note { answer, text, .. } = &bodies[0] else {
        panic!("{bodies:?}");
    };
    assert_eq!(answer.as_deref(), Some(&[0x6F, 0x00, 0x90, 0x00][..]));
    assert!(text.contains("put together from 2 commands"), "{text}");
    assert!(bodies[0].has_detail());
    assert!(
        matches!(
            &bodies[1],
            Body::Exchange {
                verdict: Verdict::Passed,
                ..
            }
        ),
        "{bodies:?}"
    );
    assert!(matches!(
        &bodies[2],
        Body::Exchange {
            verdict: Verdict::Unchecked,
            ..
        }
    ));
    assert!(a.row_results[0]
        .as_ref()
        .is_some_and(|r| r.mark == Mark::Passed));
    // Off again: only the command goes.
    a.set_follow_up(false);
    a.do_transmit();
    a.settle();
    assert_eq!(f.sent().last(), Some(&Sent::Transmit(SELECT.to_vec())));
}

#[test]
fn a_wrong_answer_is_marked_with_its_place() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x6A, 0x82]);
    let mut a = connected(&f);
    a.scenario = script("step: select\ncard: 00A40000027F10\nexpect: 9000\n");
    a.reset_row_results();
    a.set_index(0);
    a.do_transmit();
    a.settle();
    let Some((Ok(_), Verdict::Failed(why))) = last_reply(&a) else {
        panic!("{:?}", last_reply(&a));
    };
    // As a run says it: what differs, and what the status word means.
    assert_eq!(
        why,
        "byte 1 is 6A, expected 90 (SW 6A82: File or application not found)"
    );
    let r = a.row_results[0].clone().expect("row result");
    assert_eq!(r.mark, Mark::Failed);
    assert_eq!(r.short, "6A82");
}

/// With no expected answer, a run judges each command by its status word: 6283 is a warning
/// (amber, not a failure), 6D00 an error (a failure, shown as one in the exchanges).
#[test]
fn a_run_marks_status_words_by_their_category() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00])
        .answer(&CHALLENGE, &[0x62, 0x83]);
    let mut a = connected(&f);
    // The third command has no scripted answer: the fake replies 6D00.
    a.scenario = script("card: 00A40000027F10\ncard: 0084000008\ncard: 00B2000008\n");
    run_to_end(&mut a);
    assert_eq!(a.status, "Run finished: 1 passed, 1 warning, 1 failed.");
    let marks: Vec<Option<Mark>> = a
        .row_results
        .iter()
        .map(|r| r.as_ref().map(|r| r.mark))
        .collect();
    assert_eq!(
        marks,
        vec![Some(Mark::Passed), Some(Mark::Warning), Some(Mark::Failed)]
    );
    let verdicts: Vec<Verdict> = a
        .transcript
        .entries()
        .filter_map(|e| match &e.body {
            Body::Exchange { verdict, .. } => Some(verdict.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(verdicts.len(), 3);
    assert_eq!(verdicts[0], Verdict::Unchecked);
    assert_eq!(verdicts[1], Verdict::Unchecked, "a warning isn't a failure");
    assert!(
        matches!(&verdicts[2], Verdict::Failed(why) if why.starts_with("SW 6D00, an error")),
        "{verdicts:?}"
    );
}

/// Step sends a list command and judges it as a run would; a command typed in the command line
/// isn't judged.
#[test]
fn a_list_command_without_expected_answer_is_judged_by_its_status_word() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.scenario = script("card: 00B2000008\n");
    a.reset_row_results();
    a.set_index(0);
    a.do_transmit();
    a.settle();
    assert_eq!(
        a.row_results[0],
        Some(RowResult {
            mark: Mark::Failed,
            short: "6D00".into()
        })
    );
    assert!(
        matches!(last_reply(&a), Some((Ok(_), Verdict::Failed(_)))),
        "{:?}",
        last_reply(&a)
    );
    a.command_text = "00B2000108".into();
    a.do_transmit();
    a.settle();
    assert!(
        matches!(last_reply(&a), Some((Ok(_), Verdict::Unchecked))),
        "{:?}",
        last_reply(&a)
    );
}

#[test]
fn run_scenario_counts_passed_and_failed_commands() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00])
        .answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut a = connected(&f);
    // The third command has no scripted answer: the fake replies 6D00, not the 9000 expected.
    a.scenario = script("step: select\ncard: 00A40000027F10\nexpect: 9000\nstep: challenge\ncard: 0084000008\nexpect: ????????????????9000\nstep: read\ncard: 00B2000008\nexpect: 9000\n");
    run_to_end(&mut a);
    assert_eq!(a.status, "Run finished: 2 passed, 1 failed.");
    assert_eq!(transmits(&f), 3);
    assert!(messages(&a)
        .iter()
        .any(|t| t.starts_with("Some answers weren't the expected ones")));
    let results: Vec<(Mark, String)> = a
        .row_results
        .iter()
        .flatten()
        .map(|r| (r.mark, r.short.clone()))
        .collect();
    assert_eq!(
        results,
        vec![
            (Mark::Passed, "9000".into()),
            (Mark::Passed, "9000".into()),
            (Mark::Failed, "6D00".into())
        ]
    );
    let verdicts: Vec<Verdict> = a
        .transcript
        .entries()
        .filter_map(|e| match &e.body {
            Body::Exchange { verdict, .. } => Some(verdict.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(verdicts.len(), 3);
    assert_eq!(verdicts[0], Verdict::Passed);
    assert!(matches!(verdicts[2], Verdict::Failed(_)));
}

#[test]
fn a_failed_verify_stops_the_run_and_still_shows_its_answer() {
    let f = FakeSystem::with_card(READER, &ATR);
    let verify = [0x00, 0x20, 0x00, 0x00, 0x02, 0x12, 0x34];
    f.answer(&verify, &[0x63, 0xC2]);
    let mut a = connected(&f);
    a.scenario = script("step: pin\ncard: 00200000021234\nstep: after\ncard: 0084000008\n");
    run_to_end(&mut a);
    assert_eq!(transmits(&f), 1);
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x63, 0xC2]), Verdict::Unchecked))
    );
    assert!(
        last_note(&a).contains("Stopped: a VERIFY failed."),
        "{}",
        last_note(&a)
    );
}

#[test]
fn escape_stops_a_run() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.scenario = script("card: 00A40000027F10\ncard: 0084000008\n");
    a.start_run();
    a.settle();
    a.step_run(true);
    a.settle();
    assert!(!a.running);
    assert!(last_note(&a).contains(runner::STOPPED_BY_USER));
    assert_eq!(transmits(&f), 0);
}

#[test]
fn disconnecting_resets_and_forgets_the_card() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.do_disconnect(Disp::Reset);
    a.settle();
    assert!(!a.card_open);
    assert_eq!(a.card_info, None);
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Reset)));
}

#[test]
fn choosing_another_reader_closes_the_connection() {
    let f = many_readers(2);
    let mut a = connected(&f);
    a.choose_reader(1);
    a.settle();
    assert!(!a.card_open);
    assert_eq!(a.card_info, None);
    assert_eq!(a.reader, Some(1));
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Leave)));
}

#[test]
fn reader_info_shows_the_standard_attributes_and_features() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.attribute(reader::Attribute::VendorName, b"ACME\0")
        .attribute(reader::Attribute::VendorIfdType, b"R-1\0")
        .answer_control(
            card::IOCTL_GET_FEATURE_REQUEST,
            &[],
            &[0x13, 4, 0x42, 0x00, 0x00, 0x01],
        );
    let mut a = connected(&f);
    a.do_reader_info();
    a.settle();
    let note = last_reading(&a);
    assert!(
        note.contains("Vendor ACME [PC/SC part 3]\nModel R-1"),
        "{note}"
    );
    assert!(
        note.contains("13 04 42 00 00 01 CCID_ESC_COMMAND Control code 0x42000001"),
        "{note}"
    );
    assert!(
        note.starts_with(&format!(
            "Reader info, {READER}: 2 standard attributes, 1 PC/SC part 10 feature. Select it"
        )),
        "{note}"
    );
    assert_eq!(
        a.transcript.selected,
        a.transcript.last_id(),
        "shown at once"
    );
    assert_eq!(a.status, "Reader info read.");
    // Only standard calls went out: attributes and GET_FEATURE_REQUEST.
    assert!(f.sent().iter().all(|s| match s {
        Sent::Control(code, _) => *code == card::IOCTL_GET_FEATURE_REQUEST,
        _ => true,
    }));
}

/// A script row that goes to the reader is selected into the CCID escape field, and Step sends
/// it with SCardControl and checks its expected answer.
#[test]
fn a_reader_row_is_sent_as_an_escape_command() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer_control(card::IOCTL_CCID_ESCAPE, &[0x1A, 0x00], &[0x01, 0x02]);
    let mut a = connected(&f);
    a.scenario = script("step: version\nreader: 1A 00\nexpect: 01 03\ncard: 0084000008\n");
    a.reset_row_results();
    a.set_index(0);
    assert_eq!(a.escape_text, "1A 00");
    a.step_selected();
    a.settle();
    assert_eq!(transmits(&f), 0, "nothing went to the card");
    assert!(f
        .sent()
        .contains(&Sent::Control(card::IOCTL_CCID_ESCAPE, vec![0x1A, 0x00])));
    assert_eq!(
        a.row_results[0],
        Some(RowResult {
            mark: Mark::Failed,
            short: "2 bytes".into()
        })
    );
    assert!(
        matches!(last_reply(&a), Some((Ok(_), Verdict::Failed(why))) if why == "byte 2 is 02, expected 03"),
        "{:?}",
        last_reply(&a)
    );
    assert_eq!(a.index, 1, "Step moved on");
}

/// The command line holds hex only: anything else is refused before it goes out.
#[test]
fn the_command_line_refuses_what_isnt_hex() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let before = f.sent().len();
    a.command_text = "2,0 0084000008".into();
    a.send_command_line();
    a.settle();
    assert_eq!(f.sent().len(), before, "nothing went out");
    assert!(
        messages(&a)
            .iter()
            .any(|m| m.starts_with("Not hexadecimal")),
        "{:?}",
        messages(&a)
    );
}

#[test]
fn the_escape_field_starts_empty() {
    let f = FakeSystem::with_card(READER, &ATR);
    let a = app_with(&f);
    assert_eq!(a.escape_text, "");
    assert!(a.escape_history.is_empty());
}

fn feature_requests(f: &FakeSystem) -> usize {
    f.sent()
        .iter()
        .filter(|s| matches!(s, Sent::Control(c, _) if *c == card::IOCTL_GET_FEATURE_REQUEST))
        .count()
}

#[test]
fn escape_uses_the_code_the_reader_lists_once_per_connection() {
    const CODE: u32 = 0x4200_0001;
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer_control(
        card::IOCTL_GET_FEATURE_REQUEST,
        &[],
        &[0x13, 4, 0x42, 0x00, 0x00, 0x01],
    )
    .answer_control(CODE, &[0x20, 0x10], &[0x90, 0x00]);
    let mut a = connected(&f);
    a.escape_text = "2010".into();
    a.do_escape();
    a.settle();
    assert_eq!(
        f.sent().last(),
        Some(&Sent::Control(CODE, vec![0x20, 0x10]))
    );
    assert!(
        a.transcript
            .notes(Level::Info)
            .iter()
            .any(|n| n.contains("0x42000001") && n.contains("FEATURE_CCID_ESC_COMMAND")),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
    assert_eq!(a.escape_history, vec!["2010".to_string()]);

    // Asked once per connection.
    a.do_escape();
    a.settle();
    assert_eq!(feature_requests(&f), 1);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    a.do_escape();
    a.settle();
    assert_eq!(feature_requests(&f), 2);
}

#[test]
fn a_refused_escape_says_what_the_driver_needs() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.escape_text = "2010".into();
    a.do_escape();
    a.settle();
    assert_eq!(
        f.sent().last(),
        Some(&Sent::Control(card::IOCTL_CCID_ESCAPE, vec![0x20, 0x10]))
    );
    let m = messages(&a);
    assert!(m.iter().any(|t| t.contains(card::ESCAPE_HINT)), "{m:?}");
}

/// Card state: one line, the state, status and protocol in the detail, the ATR decoded below
/// (as plain text, "Protocol T1" had no colon where Reader info's values had, and a wrapped
/// value read as a new key). The readings are one line in the list, but Copy, Save... and Find
/// hold what they read: the readers' names, states and ATRs, the card's status and protocol,
/// the reader's attributes and features, indented under the line.
#[test]
fn the_readings_keep_their_fields_in_what_is_saved_and_found() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.attribute(reader::Attribute::VendorName, b"ACME\0")
        .answer_control(
            card::IOCTL_GET_FEATURE_REQUEST,
            &[],
            &[0x13, 4, 0x42, 0x00, 0x00, 0x01],
        );
    let mut a = connected(&f);
    a.do_get_status();
    a.settle();
    a.do_card_state();
    a.settle();
    a.do_reader_info();
    a.settle();
    let saved = a.transcript.to_text_of(&a.filter);
    // Card state's own ATR, not only Readers' state's.
    let card_state: String = saved
        .split("Card state, ")
        .nth(1)
        .and_then(|rest| rest.split("Reader info, ").next())
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        card_state.contains("ATR 3B 02 14 50: decoded below"),
        "{card_state}"
    );
    for held in [
        format!("Reader 1  {READER}: 0x"),
        "ATR 3B 02 14 50: decoded below".to_string(),
        "Protocol  T1".to_string(),
        "Vendor  ACME".to_string(),
        "CCID_ESC_COMMAND  Control code 0x42000001".to_string(),
        "As the smart card service gives it (SCardStatus):".to_string(),
    ] {
        assert!(
            saved
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains(&held.split_whitespace().collect::<Vec<_>>().join(" ")),
            "{held:?} in {saved}"
        );
    }
    assert!(!saved.contains("Select it"), "{saved}");
    // Under its line, indented past the time.
    let line = saved
        .lines()
        .position(|l| l.contains("Reader info, "))
        .expect("Reader info's line");
    let next = saved.lines().nth(line + 1).unwrap_or_default();
    assert!(next.starts_with(&" ".repeat(16)), "{next:?}");
    // Find looks in the fields; the list shows the line alone.
    a.filter.text = "acme".into();
    let found: Vec<String> = a
        .transcript
        .entries()
        .filter(|e| a.filter.matches(e))
        .map(|e| super::transcript::entry_text(e, false))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("Reader info, "), "{found:?}");
    a.filter.text = "3b021450".into();
    assert!(
        a.transcript
            .entries()
            .filter(|e| a.filter.matches(e))
            .any(|e| super::transcript::entry_text(e, false).starts_with("Card state, ")),
        "Find the ATR in Card state"
    );
    a.filter.text.clear();
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        assert!(drawn.contains("Reader info, "), "{drawn}");
    }
}

#[test]
fn card_state_is_a_line_and_its_fields_in_the_detail() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.do_card_state();
    a.settle();
    let n = last_reading(&a);
    let mut lines = n.lines();
    assert_eq!(
        lines.next(),
        Some(
            format!(
                "Card state, {READER}: A card is in, powered, with its protocol chosen. Select \
                 it for the details."
            )
            .as_str()
        )
    );
    assert_eq!(
        lines.next(),
        Some("As the smart card service gives it (SCardStatus):")
    );
    assert_eq!(
        lines.next(),
        Some("State A card is in, powered, with its protocol chosen.")
    );
    assert!(lines
        .next()
        .is_some_and(|l| l.starts_with("Status 0x") && l.contains("SCARD_SPECIFIC")));
    assert_eq!(lines.next(), Some("Protocol T1"));
    assert_eq!(lines.next(), Some("ATR 3B 02 14 50: decoded below"));
    assert!(n.contains(&format!("ATR of {READER}")), "{n}");
    assert_eq!(a.transcript.selected, a.transcript.last_id());
    assert_eq!(a.status, "Card state read.");
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        assert!(
            drawn.contains("SCardStatus") && drawn.contains("Protocol"),
            "{drawn}"
        );
    }
}

/// In the detail at the smallest size, a field's 8 bytes left its meaning a word a line. A
/// narrow detail shows 4 bytes and "…", the rest on hover; a wider one 8.
#[test]
fn a_narrow_detail_shows_fewer_bytes_beside_a_field() {
    // Made up: an ATR with ten historical bytes, its TCK right.
    let atr = [
        0x3B, 0x8A, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x0C,
    ];
    let f = FakeSystem::with_card(READER, &atr);
    let mut a = connected(&f);
    let connected_note = a
        .transcript
        .entries()
        .find(|e| matches!(&e.body, Body::Note { atrs, .. } if !atrs.is_empty()))
        .map(|e| e.id);
    a.transcript.selected = connected_note;
    assert!(a.transcript.selected.is_some(), "the Connected note");
    let narrow = draw_at(&mut a, true, 2, MIN_WINDOW_SIZE);
    assert!(narrow.contains("41 50 44 55 …\n"), "{narrow}");
    assert!(!narrow.contains("41 50 44 55 01 02 03 04 …"), "{narrow}");
    let wide = draw_at(&mut a, false, 2, WINDOW_SIZE);
    assert!(wide.contains("41 50 44 55 01 02 03 04 …\n"), "{wide}");
}

/// The detail of a failed exchange says why first, under its number, where the person looks;
/// one with no time shows none, not a lone "-".
#[test]
fn a_failed_exchange_s_detail_says_why_first() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let why = "byte 1 is 6A, expected 90 (SW 6A83: made up for the test)";
    let id = a.transcript.exchange(
        transcript::Channel::Card,
        vec![0x00, 0xB2, 0x01, 0x0C, 0x00],
        Ok(vec![0x6A, 0x83]),
        Some(std::time::Duration::from_millis(3)),
        Verdict::Failed(why.into()),
    );
    a.transcript.selected = Some(id);
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
        let detail = drawn.split("Copy detail").nth(1).unwrap_or_default();
        let (said, command) = (detail.find(why), detail.find("\nCommand\n"));
        assert!(
            said.is_some_and(|s| command.is_some_and(|c| s < c)),
            "{detail}"
        );
        assert_eq!(detail.matches(why).count(), 1, "said once: {detail}");
    }
    let id = a.transcript.exchange(
        transcript::Channel::Escape,
        vec![0x01, 0x02],
        Err("The reader refused it (made up for the test)".into()),
        None,
        Verdict::Unchecked,
    );
    a.transcript.selected = Some(id);
    let drawn = draw_at(&mut a, true, 2, WINDOW_SIZE);
    let meta = drawn
        .lines()
        .find(|l| l.starts_with(&format!("#{id}  ·  ")))
        .unwrap_or_default();
    assert!(!meta.is_empty() && !meta.contains(" -"), "{meta:?}");
}

#[test]
fn get_status_describes_each_reader() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.do_get_status();
    a.settle();
    let n = last_reading(&a);
    assert!(
        n.starts_with("Readers' state: 1 reader, 1 with a card. Select it for the details."),
        "{n}"
    );
    assert!(n.contains(&format!("Reader 1 {READER}: 0x")), "{n}");
    assert!(n.contains("SCARD_STATE_PRESENT a card is in"), "{n}");
    assert!(n.contains("ATR 3B 02 14 50: decoded below"), "{n}");
    assert!(
        n.contains(&format!("ATR of {READER}")),
        "the ATR decoded: {n}"
    );
    // No field is bytes: the names start under the title, with no empty column before them.
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let title = d.find("As the smart card service gives it (SCardGetStatusChange)");
    let first = d.find("Reader 1");
    assert_eq!((title.len(), first.len()), (1, 1));
    assert!(
        (first[0].min.x - title[0].min.x).abs() < 4.0,
        "{:?} under {:?}",
        first[0],
        title[0]
    );
}

#[test]
fn a_slow_card_does_not_freeze_the_window() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    f.state.lock().unwrap().delay = Duration::from_millis(400);
    a.command_text = "00A40000027F10".into();
    let t = Instant::now();
    a.do_transmit();
    // The click returns at once; the answer is still on its way and the buttons wait.
    assert!(
        t.elapsed() < Duration::from_millis(200),
        "{:?}",
        t.elapsed()
    );
    assert!(a.worker.busy());
    assert!(!a.idle());
    a.pump();
    assert_eq!(last_reply(&a), None);
    a.settle();
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
    assert!(a.idle());
}

#[test]
fn escape_during_a_slow_command_stops_after_it() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    f.state.lock().unwrap().delay = Duration::from_millis(200);
    a.scenario = script("card: 00A40000027F10\ncard: 0084000008\ncard: 0084000008\n");
    a.start_run();
    a.settle();
    a.step_run(false);
    on_its_way(&f, 1);
    a.step_run(true);
    assert!(a.running, "the run waits for the command on its way");
    a.settle();
    a.step_run(false);
    assert!(!a.running);
    let n = last_note(&a);
    assert!(n.contains(runner::STOPPED_BY_USER), "{n}");
    assert!(n.contains("Result: 1 command, 0 passed, 1 failed"), "{n}");
    assert_eq!(transmits(&f), 1);
}

#[test]
fn a_log_file_that_cannot_be_written_is_closed_and_reported() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    let p = std::env::temp_dir().join(format!("apdu-studio-ro-{}.log", std::process::id()));
    std::fs::write(&p, "").expect("create");
    a.log = Some(Journal::read_only(&p).expect("open"));
    a.command_text = "00A40000027F10".into();
    a.do_transmit();
    a.settle();
    let _ = std::fs::remove_file(&p);
    assert!(a.log.is_none(), "the log should be closed");
    let m = messages(&a);
    assert_eq!(m.len(), 1, "one report, not one per line: {m:?}");
    assert!(m[0].starts_with("Writing to the log file"), "{m:?}");
    // The command itself still went to the card.
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
}

#[test]
fn the_command_line_remembers_what_was_sent() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    for c in ["00A40000027F10", "0084000008", "0084000008", "00B2000008"] {
        a.command_text = c.into();
        a.send_command_line();
        a.settle();
    }
    assert_eq!(
        a.history,
        vec!["00A40000027F10", "0084000008", "00B2000008"]
    );
    a.command_text = "typing".into();
    a.history_back();
    assert_eq!(a.command_text, "00B2000008");
    a.history_back();
    a.history_back();
    a.history_back();
    assert_eq!(a.command_text, "00A40000027F10", "stops at the oldest");
    a.history_forward();
    assert_eq!(a.command_text, "0084000008");
    a.history_forward();
    a.history_forward();
    assert_eq!(a.command_text, "", "past the newest: an empty line");
}

#[test]
fn step_sends_the_selected_row_and_moves_on() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.scenario =
        script("step: select\ncard: 00A40000027F10\nexpect: 9000\nstep: c\ncard: 0084000008\n");
    a.reset_row_results();
    a.set_index(0);
    a.step_selected();
    a.settle();
    assert_eq!(a.index, 1);
    assert_eq!(
        a.command_text, "0084000008",
        "the next row is in the command line"
    );
    assert_eq!(
        a.row_results[0],
        Some(RowResult {
            mark: Mark::Passed,
            short: "9000".into()
        })
    );
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Passed))
    );
    a.step_selected();
    a.settle();
    assert_eq!(a.index, 1, "the last row stays selected");
    assert_eq!(transmits(&f), 2);
}

#[test]
fn step_without_a_card_does_not_move_on() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.scenario = script("card: 00A40000027F10\ncard: 0084000008\n");
    a.reset_row_results();
    a.set_index(0);
    a.step_selected();
    assert_eq!(a.index, 0);
    assert!(messages(&a)[0].starts_with("No card connection"));
}

#[test]
fn editing_rows_marks_the_scenario_modified() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.scenario = script("step: a\ncard: 00A4\nstep: b\ncard: 0084\n");
    a.reset_row_results();
    a.set_index(0);
    a.add_row();
    assert_eq!(a.index, 1);
    assert_eq!(a.scenario.commands.len(), 3);
    assert_eq!(a.row_results.len(), 3);
    assert!(a.scenario_modified);
    a.scenario.commands[1].text = "00 20 00 00 04 <PIN>".into();
    a.command_edited(1);
    assert!(
        a.scenario.commands[1].incomplete(),
        "<...> marks a placeholder"
    );
    assert_eq!(a.command_text, "00 20 00 00 04 <PIN>");
    a.move_row(true);
    assert_eq!(a.index, 0);
    assert_eq!(a.scenario.commands[0].text, "00 20 00 00 04 <PIN>");
    a.move_row(true);
    assert_eq!(a.index, 0, "the first row can't go up");
    a.delete_row();
    assert_eq!(a.scenario.commands.len(), 2);
    assert_eq!(a.scenario.commands[0].text, "00A4");
    assert_eq!(a.command_text, "00A4");
}

#[test]
fn the_demo_scenario_runs_against_the_demo_card() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    a.scenario =
        scenario::parse(include_str!("../../examples/demo.apdu")).expect("the demo script");
    a.reset_row_results();
    run_to_end(&mut a);
    let results: Vec<Option<(Mark, String)>> = a
        .row_results
        .iter()
        .map(|r| r.clone().map(|r| (r.mark, r.short)))
        .collect();
    assert_eq!(
        results,
        vec![
            Some((Mark::Passed, "9000".into())),
            Some((Mark::Passed, "9000".into())),
            Some((Mark::Passed, "9000".into())),
            Some((Mark::Failed, "6A83".into())),
            Some((Mark::Passed, "6105".into())),
            Some((Mark::Failed, "skipped".into())),
        ],
        "{}",
        a.transcript.to_text()
    );
}

// ----------------------------------------------------------------- settings

/// The theme an app shows at start, in a context of its own.
fn theme_at_start(o: &Options, f: &FakeSystem) -> egui::ThemePreference {
    let a = ApduStudio::create(o.clone(), f.opener());
    let ctx = egui::Context::default();
    a.apply_theme(&ctx);
    ctx.options(|o| o.theme_preference)
}

#[test]
fn the_theme_chosen_is_kept_for_the_next_start() {
    let f = FakeSystem::default();
    let path = crate::settings::tests::temp_file("theme-kept");
    let mut o = opts();
    o.settings = Some(path.clone());
    assert_eq!(theme_at_start(&o, &f), egui::ThemePreference::System);

    let mut a = ApduStudio::create(o.clone(), f.opener());
    let ctx = egui::Context::default();
    a.choose_theme(&ctx, egui::ThemePreference::Dark);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    drop(a);
    assert_eq!(theme_at_start(&o, &f), egui::ThemePreference::Dark);

    // --theme wins for its run, and leaves the kept theme alone.
    let mut once = o.clone();
    once.theme = Some(egui::Theme::Light);
    assert_eq!(theme_at_start(&once, &f), egui::ThemePreference::Light);
    assert_eq!(
        crate::settings::load(&path).0.theme,
        egui::ThemePreference::Dark
    );
    if let Some(dir) = path.parent().and_then(std::path::Path::parent) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_newer_settings_file_is_not_written_over() {
    let f = FakeSystem::default();
    let path = crate::settings::tests::temp_file("theme-newer");
    let newer = "version = 9\ntheme = \"dark\"\nzoom = 2\n";
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).expect("dir");
    }
    std::fs::write(&path, newer).expect("write");
    let mut o = opts();
    o.settings = Some(path.clone());
    assert_eq!(theme_at_start(&o, &f), egui::ThemePreference::Dark);
    let mut a = ApduStudio::create(o, f.opener());
    a.choose_theme(&egui::Context::default(), egui::ThemePreference::Light);
    assert!(a.status.contains("newer version"), "{}", a.status);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), newer);
    if let Some(dir) = path.parent().and_then(std::path::Path::parent) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_theme_that_cannot_be_written_says_so() {
    let f = FakeSystem::default();
    let path = crate::settings::tests::temp_file("theme-blocked");
    let Some(root) = path.parent().and_then(std::path::Path::parent) else {
        panic!("no parent")
    };
    std::fs::create_dir_all(root).expect("dir");
    // A file where the settings folder should be.
    std::fs::write(root.join("settings"), b"x").expect("file");
    let mut o = opts();
    o.settings = Some(path.clone());
    let mut a = ApduStudio::create(o, f.opener());
    let ctx = egui::Context::default();
    a.choose_theme(&ctx, egui::ThemePreference::Dark);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    assert!(a.status.contains("could not be kept"), "{}", a.status);
    let _ = std::fs::remove_dir_all(root);
}

/// Without a settings file (the system names no folder for it), the theme still changes, for
/// this run only, and nothing is said.
#[test]
fn without_a_settings_file_the_theme_lasts_the_run() {
    let f = FakeSystem::default();
    let mut a = ApduStudio::create(opts(), f.opener());
    let ctx = egui::Context::default();
    a.choose_theme(&ctx, egui::ThemePreference::Dark);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    assert!(!a.status.contains("theme"), "{}", a.status);
}

// ----------------------------------------------------------------- drawing

/// Draws `frames` frames of the window headless, at the default size; the text the last one
/// drew.
fn draw(a: &mut ApduStudio, dark: bool, frames: usize) -> String {
    draw_at(a, dark, frames, WINDOW_SIZE)
}

fn draw_at(a: &mut ApduStudio, dark: bool, frames: usize, size: [f32; 2]) -> String {
    draw_each(a, dark, frames, size, |_| {})
}

/// The text of `shape` and what it holds, a line for each piece.
fn shape_text(shape: &egui::Shape, out: &mut String) {
    match shape {
        egui::Shape::Text(t) => {
            out.push_str(t.galley.text());
            out.push('\n');
        }
        egui::Shape::Vec(v) => v.iter().for_each(|s| shape_text(s, out)),
        _ => {}
    }
}

/// Draws `frames` frames and calls `each` after every one; the text the last one drew.
fn draw_each(
    a: &mut ApduStudio,
    dark: bool,
    frames: usize,
    size: [f32; 2],
    mut each: impl FnMut(&ApduStudio),
) -> String {
    let mut text = String::new();
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    for _ in 0..frames {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| a.frame(ui));
        // No renderer here: drop the textures egui would have uploaded.
        out.textures_delta.clear();
        text.clear();
        for s in &out.shapes {
            shape_text(&s.shape, &mut text);
        }
        each(a);
    }
    text
}

/// A Find that matched nothing left a blank pane. The list says why, and how to see the entries
/// again.
#[test]
fn a_find_that_matches_nothing_says_so() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.filter.text = "zzzz".into();
    let text = draw(&mut a, true, 2);
    let said = "Nothing holds \"zzzz\". Clear the search to see the one there is.";
    assert!(text.contains(said), "{text}");
    a.do_card_state();
    a.settle();
    let total = a.transcript.len();
    let text = draw(&mut a, true, 2);
    let said = format!("Nothing holds \"zzzz\". Clear the search to see all {total}.");
    assert!(text.contains(&said), "{text}");
    a.filter.problems_only = true;
    a.filter.text.clear();
    let text = draw(&mut a, false, 2);
    assert!(
        text.contains("No problems: nothing failed or warned."),
        "{text}"
    );
    // Something found: no such line.
    a.filter.problems_only = false;
    a.filter.text = "Connected".into();
    let text = draw(&mut a, true, 2);
    assert!(
        !text.contains("Nothing holds") && text.contains("Connected to"),
        "{text}"
    );
}

/// A wide window, to check the layout at.
const WIDE_WINDOW: [f32; 2] = [1700.0, 1000.0];

/// Draws `a` at the smallest, the default and a wide size, in both themes, and checks that no
/// row ran past its pane: egui lets a row do it with nothing to show it.
fn fits_everywhere(a: &mut ApduStudio, what: &str) {
    for size in [MIN_WINDOW_SIZE, WINDOW_SIZE, WIDE_WINDOW] {
        for dark in [false, true] {
            draw_at(a, dark, 3, size);
            assert!(
                a.overflows.is_empty(),
                "{what}, at {size:?}, dark {dark}: {:?}",
                a.overflows
            );
        }
    }
}

/// The script's pane leaves the exchanges 540 points at the smallest size, where 480 left them
/// 420, too little for their toolbar and the detail's; their rows fold, so the fit alone
/// doesn't tell. At the default size the pane keeps its 480.
#[test]
fn the_exchanges_keep_540_points_at_the_smallest_size() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    for (size, left) in [(MIN_WINDOW_SIZE, 360.0), (WINDOW_SIZE, 480.0)] {
        let mut d = Driven::sized(size);
        for _ in 0..3 {
            d.frame(&mut a, 0.05, Vec::new());
        }
        let title = d.find("Exchanges");
        assert_eq!(title.len(), 1, "{title:?}");
        let x = title[0].min.x;
        assert!(
            (x - left).abs() < 16.0,
            "the exchanges start at {x}, near {left}, at {size:?}"
        );
    }
}

/// At the smallest size the connection bar ran past the window's edge once a card was
/// connected, a long reader's name widened its menu even at the default size, the exchanges'
/// toolbar fell onto its title, the detail's header pushed the fields out, and a long script's
/// name ran under its buttons. No row runs past its pane now, at any size, in either theme.
#[test]
fn every_row_fits_its_pane_at_every_size() {
    // Connected, an exchange's detail open, with its five buttons.
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(
        &[0x00, 0x84, 0x00, 0x00, 0x08],
        &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
    );
    let mut a = connected(&f);
    a.command_text = "00 84 00 00 08".into();
    a.do_transmit();
    a.settle();
    a.transcript.selected = a.transcript.last_id();
    fits_everywhere(&mut a, "connected, an exchange's detail open");
    // A run's counts beside its controls, or under them.
    a.scenario = script(
        "card: 00 84 00 00 08\nexpect: ?? ?? ?? ?? ?? ?? ?? ?? 90 00\ncard: 00 84 00 00 08\nexpect: 6A 82\n",
    );
    a.reset_row_results();
    run_to_end(&mut a);
    assert!(a.status.contains("1 passed, 1 failed"), "{}", a.status);
    fits_everywhere(&mut a, "a run's counts");
    // A long script's name, a long log path, a Find.
    a.file = Some(std::path::PathBuf::from(
        "C:\\Tools\\ApduStudio\\scripts\\personalisation-campaign-of-december-all-records.apdu",
    ));
    a.log_path = std::path::PathBuf::from(
        "C:\\Tools\\ApduStudio\\logs\\personalisation-campaign-december\\ApduStudio-session.log",
    );
    a.filter.text = "90 00".into();
    fits_everywhere(&mut a, "long names");
    // The card gone: Reconnect beside Disconnect.
    a.card_removed = true;
    fits_everywhere(&mut a, "the card gone");
    // A note's detail: two buttons.
    a.card_removed = false;
    a.do_card_state();
    a.settle();
    a.transcript.selected = a.transcript.last_id();
    fits_everywhere(&mut a, "a note's detail");

    // A long reader's name, as dual-interface readers have.
    let long = "ApduStudio Test Dual Interface Reader with a Long Name [Contactless Reader] \
                (00112233445566) 01 00";
    let f = FakeSystem::with_card(long, &ATR);
    let mut a = connected(&f);
    fits_everywhere(&mut a, "a long reader's name");
    // Not connected, then waiting for a card.
    a.do_disconnect(Disp::Leave);
    a.settle();
    fits_everywhere(&mut a, "not connected");
    a.waiting = Some((Share::Shared, Proto::Any));
    fits_everywhere(&mut a, "waiting for a card");
    a.waiting = None;
    // A JavaScript script.
    let p = js_script(
        "fits",
        r#"
export const meta = { description: "Reads the counter, then its records, one by one" };
export const params = { aid: { label: "AID", type: "hex", min: 5, max: 16, default: "F0 41 50 44 55 01" } };
export default function () {}
"#,
    );
    a.open_js(p);
    a.settle();
    assert!(a.js.is_some(), "{}", a.status);
    fits_everywhere(&mut a, "a JavaScript script");
}

/// A reader's name cut at the smallest size shows whole on hover, even one cut by a few points;
/// a name that just fits doesn't. The room is measured from the style, as the menu measures it:
/// its width less its padding and its arrow.
#[test]
fn a_cut_reader_s_name_shows_whole_on_hover() {
    // The menu's width at the smallest size, and whether hovering it shows the name again.
    let hovered = |name: &str| {
        let f = FakeSystem::with_card(name, &ATR);
        let mut a = connected(&f);
        let mut d = Driven::sized(MIN_WINDOW_SIZE);
        d.wait(&mut a, 0.05);
        let menu = d.find(name);
        assert_eq!(menu.len(), 1, "{name}: {menu:?}");
        d.move_to(&mut a, menu[0].center());
        d.wait(&mut a, 1.0);
        (menu[0].width(), d.find(name).len() > 1)
    };
    let (menu_w, whole) = hovered("Phone Lab Handset 2007 with a Longer Model Name (NFC)");
    assert!(whole, "a long name whole on hover");

    // A name that ends just inside the room, and the same one letter longer.
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    let (mut fits, mut cut) = (String::new(), String::new());
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let s = ui.spacing();
        let room = menu_w - 2.0 * s.button_padding.x - s.icon_spacing - s.icon_width;
        let w = |t: &str| widgets::text_width(ui, t, egui::TextStyle::Button);
        let mut name = "Phone Lab Handset ".to_string();
        while let Some(c) = ['W', 'm', 'e', 'i']
            .into_iter()
            .find(|c| w(&format!("{name}{c}")) <= room)
        {
            name.push(c);
        }
        fits = name.clone();
        cut = format!("{name}i");
        let (a, b) = (w(&fits), w(&cut));
        assert!(
            a <= room && room < b && b <= room + 4.0,
            "{a} and {b} around {room}"
        );
    });
    out.textures_delta.clear();
    assert!(!hovered(&fits).1, "{fits}: it fits, nothing on hover");
    assert!(
        hovered(&cut).1,
        "{cut}: cut by a few points, whole on hover"
    );
}

/// The reader's menu is 260 points for a short name at every size; a long name widens it, up to
/// 480, where the row has room (at the wide size the name was cut with room to spare).
#[test]
fn a_long_reader_s_name_widens_its_menu_where_there_is_room() {
    let menu_at = |name: &str, size: [f32; 2]| -> f32 {
        let f = FakeSystem::with_card(name, &ATR);
        let mut a = connected(&f);
        let mut d = Driven::sized(size);
        for _ in 0..3 {
            d.frame(&mut a, 0.05, Vec::new());
        }
        let (label, refresh) = (d.find("Reader"), d.find("Refresh"));
        assert!(
            !label.is_empty() && refresh.len() == 1,
            "{label:?} {refresh:?}"
        );
        refresh[0].min.x - label[0].max.x
    };
    let long = "ApduStudio Test Dual Interface Reader with a Long Name [Contactless Reader] \
                (00112233445566) 01 00";
    let short = menu_at(READER, WIDE_WINDOW);
    assert!((260.0..290.0).contains(&short), "{short}");
    assert!(
        (menu_at(READER, MIN_WINDOW_SIZE) - short).abs() < 1.0,
        "a short name's menu is the same at every size"
    );
    let wide = menu_at(long, WIDE_WINDOW);
    assert!((480.0..510.0).contains(&wide), "{wide}");
    let smallest = menu_at(long, MIN_WINDOW_SIZE);
    assert!(smallest < 290.0, "{smallest}");
}

/// The scenario list fills its panel's width, and the row editor below it ends at the panel's
/// bottom, from the first frame on and without moving afterwards: with no command (a short
/// line in the list, a one-line editor) and with a selected command (a three-field editor).
#[test]
fn the_scenario_list_fills_its_panel_from_the_first_frame() {
    let f = crate::demo::system();
    let mut empty = ApduStudio::create(opts(), f.opener());
    empty.settle();
    let mut loaded = ApduStudio::create(opts(), f.opener());
    loaded.settle();
    loaded.scenario =
        scenario::parse(include_str!("../../examples/demo.apdu")).expect("the demo script");
    loaded.reset_row_results();
    loaded.index = 0;
    for (name, a) in [("empty", &mut empty), ("loaded", &mut loaded)] {
        for size in [WINDOW_SIZE, MIN_WINDOW_SIZE] {
            let mut seen: Vec<ScenarioLayout> = Vec::new();
            draw_each(a, false, 4, size, |a| seen.push(a.scenario_layout));
            let Some(first) = seen.first().copied() else {
                panic!("{name}: nothing drawn");
            };
            let at = format!("{name} at {size:?}: {first:?}");
            assert!(first.panel.is_positive(), "{at}");
            assert!(
                (first.list.width() - first.panel.width()).abs() < 1.0,
                "the list is as wide as its panel, {at}"
            );
            assert!(
                (first.panel.bottom() - first.content_bottom).abs() < 1.0,
                "the editor ends at the panel's bottom, {at}"
            );
            for l in &seen {
                assert_eq!(l.list, first.list, "the list holds still, {at}");
            }
        }
    }
    // A selection changes the editor's height, and the list's with it.
    let editor =
        |a: &ApduStudio| a.scenario_layout.content_bottom - a.scenario_layout.list.bottom();
    assert!(
        editor(&loaded) > editor(&empty) + 20.0,
        "{:?} {:?}",
        loaded.scenario_layout,
        empty.scenario_layout
    );
}

#[test]
fn the_window_draws_in_both_themes_with_a_full_session() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    draw(&mut a, false, 2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    a.scenario =
        scenario::parse(include_str!("../../examples/demo.apdu")).expect("the demo script");
    a.reset_row_results();
    run_to_end(&mut a);
    for i in 0..300 {
        a.transcript
            .note(Level::Info, format!("note {i}\nsecond line"));
    }
    let third = a.transcript.entries().nth(3).map(|e| e.id);
    a.transcript.selected = third;
    draw(&mut a, false, 3);
    draw(&mut a, true, 3);
    draw_at(&mut a, true, 3, MIN_WINDOW_SIZE);
    assert!(a.transcript.len() > 300);
    // The connection's note: its ATR decoded in the detail.
    let with_atr = a
        .transcript
        .entries()
        .find(|e| matches!(&e.body, Body::Note { atrs, .. } if !atrs.is_empty()))
        .map(|e| e.id);
    assert!(with_atr.is_some());
    a.transcript.selected = with_atr;
    draw(&mut a, false, 3);
    draw_at(&mut a, true, 3, MIN_WINDOW_SIZE);
    // Filtered: only the problems, then a text no entry holds.
    a.filter.problems_only = true;
    draw(&mut a, false, 3);
    a.filter.text = "nothing holds this".into();
    draw_at(&mut a, true, 3, MIN_WINDOW_SIZE);
}

/// At the window's narrowest, a contactless card's long ATR (20 bytes, as PC/SC part 3 builds
/// them) stops before the buttons on its right: cut short, never under them.
#[test]
fn a_long_atr_stops_before_the_buttons_at_the_narrowest() {
    let atr: Vec<u8> = [0x3B, 0x8F, 0x80, 0x01]
        .into_iter()
        .chain(0x40..0x50)
        .collect();
    let f = FakeSystem::with_card(READER, &atr);
    let mut a = connected(&f);
    let mut d = Driven::sized(MIN_WINDOW_SIZE);
    for _ in 0..3 {
        d.frame(&mut a, 0.05, Vec::new());
    }
    let button = d.find("Readers' state");
    assert_eq!(button.len(), 1, "the button shows once");
    let out = d.last.as_ref().expect("a frame");
    let update = out
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("accesskit");
    let atr_places: Vec<f64> = update
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.value()
                .or(n.label())
                .is_some_and(|t| t.starts_with("3B 8F 80 01"))
        })
        .filter_map(|(_, n)| n.bounds())
        .map(|b| b.x1)
        .collect();
    assert!(!atr_places.is_empty(), "the ATR shows");
    for right in atr_places {
        assert!(
            right <= f64::from(button[0].min.x),
            "the ATR ends at {right}, under the button that starts at {}",
            button[0].min.x
        );
    }
}

/// The window drawn headless with the clock and the pointer in the test's hands. Widgets are
/// found by the text they show, in the accessibility tree egui builds for screen readers.
struct Driven {
    ctx: egui::Context,
    time: f64,
    /// What was copied to the clipboard, in order.
    copied: Vec<String>,
    last: Option<egui::FullOutput>,
    /// The window's size, in points.
    size: [f32; 2],
}

/// Where widgets show exactly `text` in a frame's output (a label's text or a button's): each
/// place once (a label's text may have a node of its own, at the same place).
fn places(out: &egui::FullOutput, text: &str) -> Vec<egui::Rect> {
    let Some(update) = out.platform_output.accesskit_update.as_ref() else {
        return Vec::new();
    };
    update
        .nodes
        .iter()
        .filter(|(_, n)| n.value().or(n.label()) == Some(text))
        .filter_map(|(_, n)| n.bounds())
        .map(|b| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        })
        .fold(Vec::new(), |mut places: Vec<egui::Rect>, p| {
            // A label's node and its text's may differ by a fraction of a point.
            let same =
                |q: &egui::Rect| (q.min - p.min).length() < 0.5 && (q.max - p.max).length() < 0.5;
            if !places.iter().any(same) {
                places.push(p);
            }
            places
        })
}

impl Driven {
    /// Taller than the default, so the whole detail shows without scrolling.
    const SIZE: [f32; 2] = [1400.0, 1000.0];

    fn new() -> Self {
        let ctx = egui::Context::default();
        widgets::apply_style(&ctx);
        ctx.enable_accesskit();
        Self {
            ctx,
            time: 0.0,
            copied: Vec::new(),
            last: None,
            size: Self::SIZE,
        }
    }

    /// A window of another size.
    fn sized(size: [f32; 2]) -> Self {
        Self {
            size,
            ..Self::new()
        }
    }

    /// One frame, `dt` seconds after the last one, with these input events.
    fn frame(&mut self, a: &mut ApduStudio, dt: f64, events: Vec<egui::Event>) {
        self.time += dt;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size[0], self.size[1]),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| a.frame(ui));
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied.push(t.clone());
            }
        }
        self.last = Some(out);
    }

    /// Where widgets show exactly `text` on the last frame (a label's text or a button's): each
    /// place once (a label's text may have a node of its own, at the same place).
    fn find(&self, text: &str) -> Vec<egui::Rect> {
        self.last
            .as_ref()
            .map(|o| places(o, text))
            .unwrap_or_default()
    }

    fn move_to(&mut self, a: &mut ApduStudio, pos: egui::Pos2) {
        self.frame(a, 0.05, vec![egui::Event::PointerMoved(pos)]);
    }

    /// Presses and releases the main button at `pos`, then draws the frame that shows the result.
    fn click(&mut self, a: &mut ApduStudio, pos: egui::Pos2) {
        for pressed in [true, false] {
            let event = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(a, 0.05, vec![event]);
        }
        self.frame(a, 0.05, Vec::new());
    }

    /// Keeps the pointer still for `secs`, then draws one more frame.
    fn wait(&mut self, a: &mut ApduStudio, secs: f64) {
        self.frame(a, secs, Vec::new());
        self.frame(a, 0.05, Vec::new());
    }
}

/// Hovering bytes in the detail opens a tooltip with them whole and a Copy button, for short
/// bytes as for shortened ones; the tooltip stays open while the pointer moves onto the button,
/// and a click copies the bytes as the tooltip shows them.
#[test]
fn the_detail_s_bytes_have_a_tooltip_that_copies_them() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.command_text = "00 A4 04 00 0A A1 23 45 67 89 01 02 03 04 05 00".into();
    a.do_transmit();
    a.settle();
    let exchange = a
        .transcript
        .entries()
        .rfind(|e| matches!(e.body, Body::Exchange { .. }))
        .map(|e| e.id);
    a.transcript.selected = exchange;
    let mut d = Driven::new();
    d.wait(&mut a, 0.05);
    // The exchanges' own Copy button: the tooltip's is the other one.
    let others = d.find("Copy");
    let away = egui::pos2(Driven::SIZE[0] - 4.0, Driven::SIZE[1] - 4.0);
    for (shown, whole) in [
        ("A4", "A4"),
        ("A1 23 45 67 89 01 02 03 …", "A1 23 45 67 89 01 02 03 04 05"),
    ] {
        let at = d.find(shown);
        assert_eq!(at.len(), 1, "{shown:?} in the detail");
        d.move_to(&mut a, at[0].center());
        d.wait(&mut a, 1.0);
        let copy: Vec<_> = d
            .find("Copy")
            .into_iter()
            .filter(|p| !others.contains(p))
            .collect();
        assert_eq!(copy.len(), 1, "a Copy button when hovering {shown:?}");
        assert!(!d.find(whole).is_empty(), "{whole:?} in the tooltip");
        d.move_to(&mut a, copy[0].center());
        d.click(&mut a, copy[0].center());
        assert_eq!(d.copied.last().map(String::as_str), Some(whole));
        // The button says it copied, on one line: same place, same size (the tooltip is sized
        // on its first frame, so a longer word would wrap).
        assert_eq!(d.find("Copied"), copy, "Copied after copying {shown:?}");
        // The tooltip stays open under the pointer, and its button says Copy again.
        d.wait(&mut a, 2.0);
        assert!(d.find("Copied").is_empty(), "still Copied after 2 s");
        assert_eq!(
            d.find("Copy").len(),
            others.len() + 1,
            "the tooltip stays open"
        );
        // Moving away closes the tooltip.
        d.move_to(&mut a, away);
        d.wait(&mut a, 1.0);
        assert_eq!(d.find("Copy"), others, "the tooltip closed");
        assert!(d.find("Copied").is_empty());
    }
    assert_eq!(d.copied.len(), 2);
}

#[test]
fn notes_with_an_atr_open_its_decoding_and_other_notes_open_nothing() {
    fn last_atrs(a: &ApduStudio) -> Vec<(String, Vec<u8>)> {
        match a.transcript.entries().last().map(|e| &e.body) {
            Some(Body::Note { atrs, .. }) => atrs.clone(),
            other => panic!("not a note: {other:?}"),
        }
    }
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let ours = vec![(READER.to_string(), ATR.to_vec())];
    assert_eq!(last_atrs(&a), ours, "Connected");
    a.do_card_state();
    a.settle();
    assert_eq!(last_atrs(&a), ours, "Card state");
    a.do_get_status();
    a.settle();
    assert_eq!(last_atrs(&a), ours, "Readers' state");
    assert!(a
        .transcript
        .entries()
        .last()
        .is_some_and(|e| e.body.has_detail()));
    a.transcript.note(Level::Info, "Disconnected");
    assert!(last_atrs(&a).is_empty());
    assert!(!a
        .transcript
        .entries()
        .last()
        .is_some_and(|e| e.body.has_detail()));
}

// ----------------------------------------------------------------- live

/// The real smart card service through the reader thread; run with `cargo test -- --ignored`.
/// Only lists the readers and reads their state: it never connects to a card.
#[test]
#[ignore]
fn the_real_service_through_the_reader_thread() {
    let _live = reader::live_test();
    let mut a = ApduStudio::create(opts(), reader::PcscSystem::opener());
    a.settle();
    eprintln!("start: {}", a.status);
    if a.readers.is_empty() {
        // The texts the window writes (actions/): no reader, or no service.
        assert!(
            a.status.starts_with("No smart card reader found")
                || a.status.starts_with("Can't reach the smart card service"),
            "{}",
            a.status
        );
        return;
    }
    assert!(a.status.starts_with("Reader: "), "{}", a.status);
    a.do_get_status();
    a.settle();
    eprintln!("{}", last_note(&a));
    assert_eq!(a.status, "Readers' state read.");
    assert!(last_note(&a).contains(&a.readers[0]));
    assert!(!a.card_open, "nothing was connected");
}

/// A real card, read only; run with `cargo test real_card -- --ignored --nocapture`.
/// Connects in shared mode, reads the card's state and the reader's info, and disconnects
/// with Leave Card (no reset). It sends no APDU to the card, so any card may be in the reader.
#[test]
#[ignore]
fn a_real_card_read_only() {
    let _live = reader::live_test();
    let mut a = ApduStudio::create(opts(), reader::PcscSystem::opener());
    a.settle();
    let Some(name) = a.readers.first().cloned() else {
        eprintln!("no reader: {}", a.status);
        return;
    };
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    if !a.card_open {
        // An empty reader waits for a card instead; any other reason is a failure, not a pass
        // that read nothing.
        assert!(a.waiting.is_some(), "{name}: not connected: {}", a.status);
        eprintln!("{name}: no card connected ({})", a.status);
        return;
    }
    eprintln!("{}\n{}", a.status, last_note(&a));
    assert!(a.status.starts_with("Connected ("), "{}", a.status);
    assert!(a.card_info.as_ref().is_some_and(|i| !i.atr.is_empty()));

    a.do_card_state();
    a.settle();
    eprintln!("{}\n{}", a.status, last_note(&a));
    assert_eq!(a.status, "Card state read.");

    // Reader info: standard attributes (SCardGetAttrib) and part 10 features, nothing to the card.
    a.do_reader_info();
    a.settle();
    eprintln!("{}\n{}", a.status, last_note(&a));
    assert_eq!(a.status, "Reader info read.");

    // GET_FEATURE_REQUEST (PC/SC part 10) asks the reader which features it has: nothing goes
    // to the card. Readers without part 10 support refuse it, which is fine.
    a.worker.call(
        |d| {
            let l = d.link()?;
            let reply = l.control(card::IOCTL_GET_FEATURE_REQUEST, &[], 256);
            Some((reply, card::escape_code(l)))
        },
        |_: &mut ApduStudio, r| match r {
            Ok(Some((Ok(reply), code))) => eprintln!(
                "features: {:02X?}\n{}",
                card::features(&reply),
                code.describe()
            ),
            Ok(Some((Err(e), code))) => {
                eprintln!("GET_FEATURE_REQUEST refused: {e:?}\n{}", code.describe())
            }
            other => eprintln!("no answer: {other:?}"),
        },
    );
    a.settle();

    a.do_disconnect(Disp::Leave);
    a.settle();
    eprintln!("{}", a.status);
    assert!(!a.card_open, "{}", a.status);
}

/// The statuses, what was sent, the log and the exchanges of a few script runs are those of
/// `tests/golden/runs.txt`: a change of behaviour shows there. When it is meant,
/// `GOLDEN_UPDATE=1 cargo test golden` writes the file again, to commit with the change.
#[test]
fn the_golden_runs_are_unchanged() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/runs.txt");
    let dump = golden_runs().replace("\r\n", "\n");
    if std::env::var_os("GOLDEN_UPDATE").is_some() {
        std::fs::create_dir_all(path.parent().expect("its folder")).expect("tests/golden");
        std::fs::write(&path, &dump).expect("write tests/golden/runs.txt");
        return;
    }
    // A checkout may end the lines with CRLF.
    let kept = std::fs::read_to_string(&path)
        .expect("tests/golden/runs.txt (GOLDEN_UPDATE=1 cargo test golden writes it)")
        .replace("\r\n", "\n");
    if kept != dump {
        let first = kept
            .lines()
            .zip(dump.lines())
            .position(|(k, d)| k != d)
            .unwrap_or_else(|| kept.lines().count().min(dump.lines().count()));
        panic!(
            "the runs differ from tests/golden/runs.txt from line {}:\n  kept: {:?}\n  now:  {:?}\n\
             If the change is meant: GOLDEN_UPDATE=1 cargo test golden",
            first + 1,
            kept.lines().nth(first).unwrap_or_default(),
            dump.lines().nth(first).unwrap_or_default()
        );
    }
}

/// The dump `the_golden_runs_are_unchanged` compares.
fn golden_runs() -> String {
    let verify: [u8; 7] = [0x00, 0x20, 0x00, 0x00, 0x02, 0x12, 0x34];
    let cases: [(&str, u32, Option<u32>); 4] = [
        (
            "step: select\ncard: 00A40000027F10\nexpect: 9000\nstep: challenge\ncard: 0084000008\n\
             expect: ?? ?? ?? ?? ?? ?? ?? ?? 90 00\nstep: read\ncard: 00B2000008\nexpect: 9000\n\
             step: incomplete\ncard: 00A4 <P1>\nstep: short\ncard: 0084000008\nexpect: 0102 *\n",
            2,
            None,
        ),
        (
            "step: pin\ncard: 00200000021234\nstep: after\ncard: 0084000008\n",
            3,
            None,
        ),
        (
            "step: a\ncard: 00A40000027F10\nstep: b\ncard: 0084000008\n",
            3,
            Some(4),
        ),
        ("step: reader\nreader: 0084000008\nexpect: 9000\n", 1, None),
    ];
    let mut dump = String::new();
    for (i, (text, iters, esc_at)) in cases.iter().enumerate() {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&SELECT, &[0x90, 0x00])
            .answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00])
            .answer(&verify, &[0x63, 0xC2]);
        let mut a = connected(&f);
        let logp = std::env::temp_dir().join(format!("apdu-studio-golden-{i}.log"));
        a.log = Some(Journal::create(&logp).expect("log"));
        a.scenario = script(text);
        a.repeat_count = iters.to_string();
        a.start_run();
        a.settle();
        dump.push_str(&format!("== case {i}\n[status] {}\n", a.status));
        let mut n = 0;
        while a.running && n < 200 {
            a.step_run(*esc_at == Some(n));
            a.settle();
            dump.push_str(&format!(
                "[step {n}] index={} command={:?} status={}\n",
                a.index, a.command_text, a.status
            ));
            n += 1;
        }
        a.log = None;
        let exchanges: Vec<String> = a
            .transcript
            .entries()
            .map(|e| match &e.body {
                Body::Exchange {
                    channel,
                    sent,
                    reply,
                    verdict,
                    ..
                } => format!("{channel:?} {sent:02X?} -> {reply:02X?} {verdict:?}"),
                Body::Note { level, text, .. } => format!("{level:?}: {text}"),
            })
            .collect();
        dump.push_str(&format!(
            "[exchanges]\n{}\n[sent] {:?}\n[log]\n{}\n",
            exchanges.join("\n"),
            f.sent(),
            std::fs::read_to_string(&logp).expect("read log")
        ));
        let _ = std::fs::remove_file(&logp);
    }
    // The version changes at each release, the times and the log's folder from one machine
    // to another, the control codes from one system to another (SCARD_CTL_CODE); the runs
    // don't.
    let dump = dump
        .replace(crate::app::APP_VERSION, "<version>")
        .replace(&log_path().display().to_string(), "<log>")
        .replace(
            &format!("Control({}, ", card::IOCTL_GET_FEATURE_REQUEST),
            "Control(IOCTL_GET_FEATURE_REQUEST, ",
        )
        .replace(
            &format!("Control({}, ", card::IOCTL_CCID_ESCAPE),
            "Control(IOCTL_CCID_ESCAPE, ",
        );
    without_times(&dump)
}

/// `text` with "<t>" in place of every number of milliseconds ("done in 12 ms").
fn without_times(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(" ms") {
        let head = &rest[..i];
        let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 {
            out.push_str(&head[..head.len() - digits]);
            out.push_str("<t>");
        } else {
            out.push_str(head);
        }
        out.push_str(" ms");
        rest = &rest[i + 3..];
    }
    out.push_str(rest);
    out
}

/// A fake service with `n` readers, a card in each.
fn many_readers(n: usize) -> FakeSystem {
    let f = FakeSystem::with_card(READER, &ATR);
    {
        let mut s = f.state.lock().unwrap();
        for i in 1..n {
            s.readers.push(FakeReader {
                name: format!("Test Reader {i}"),
                card: Some(FakeCard {
                    atr: ATR.to_vec(),
                    protocol: Protocol::T1,
                }),
                inserted: 0,
            });
        }
    }
    f
}

#[test]
fn more_than_four_readers_are_listed_and_described() {
    let f = many_readers(12);
    let mut a = app_with(&f);
    assert_eq!(a.readers.len(), 12);
    assert!(a.status.starts_with("Reader: "), "{}", a.status);
    // 12 readers need two status calls on Windows (10 at most each).
    a.do_get_status();
    a.settle();
    assert_eq!(a.status, "Readers' state read.");
    let n = last_reading(&a);
    for i in 0..12 {
        assert!(
            n.contains(&format!("Reader {} Test Reader {i}: ", i + 1)),
            "reader {i} missing:\n{n}"
        );
    }
}

#[test]
fn the_reader_list_is_capped() {
    let a = app_with(&many_readers(card::MAX_READERS + 3));
    assert_eq!(a.readers.len(), card::MAX_READERS);
    assert!(messages(&a)
        .iter()
        .any(|m| m.ends_with("only the first 64 are listed.")));
}

// ----------------------------------------------------------------- help

/// Runs one frame per entry, pressing that key (if any) in it.
fn frames_with_keys(a: &mut ApduStudio, keys: &[Option<egui::Key>]) {
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    for key in keys {
        let events = key
            .map(|k| {
                vec![egui::Event::Key {
                    key: k,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]
            })
            .unwrap_or_default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(WINDOW_SIZE[0], WINDOW_SIZE[1]),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| a.frame(ui));
        out.textures_delta.clear();
    }
}

/// A settings file that couldn't be read at the start is never written over: it may hold what
/// the person set, out of reach for a moment.
#[test]
fn settings_that_could_not_be_read_are_not_written_over() {
    let f = FakeSystem::default();
    // A folder where the file should be: it can't be read.
    let path = crate::settings::tests::temp_file("unreadable");
    std::fs::create_dir_all(&path).unwrap();
    let mut o = opts();
    o.settings = Some(path.clone());
    let mut a = ApduStudio::create(o, f.opener());
    a.settle();
    a.set_follow_up(!a.settings.follow_up);
    assert!(
        messages(&a)
            .iter()
            .any(|m| m.contains("couldn't be read when")),
        "{:?}",
        messages(&a)
    );
    assert!(path.is_dir(), "left as it was");
    if let Some(dir) = path.parent().and_then(std::path::Path::parent) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// One frame in which the person closes the window: whether the window stays open.
fn frame_closing(a: &mut ApduStudio) -> bool {
    window_commands(a, true).contains(&egui::ViewportCommand::CancelClose)
}

/// One frame, in which the person closes the window or not: what the window asks of its
/// viewport.
fn window_commands(a: &mut ApduStudio, closing: bool) -> Vec<egui::ViewportCommand> {
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(WINDOW_SIZE[0], WINDOW_SIZE[1]),
        )),
        ..Default::default()
    };
    if closing {
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
    }
    let mut out = ctx.run_ui(input, |ui| a.frame(ui));
    out.textures_delta.clear();
    out.viewport_output
        .into_values()
        .flat_map(|v| v.commands)
        .collect()
}

/// Closing during a run asks; then the run stops, the card is disconnected as the connection
/// bar says, and the window closes.
#[test]
fn closing_during_a_run_stops_it_and_disconnects_as_chosen() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    a.scenario = script("card: 00 84 00 00 08\ncard: 00 84 00 00 08\ncard: 00 84 00 00 08\n");
    a.start_run();
    a.settle();
    assert!(a.running);
    assert!(frame_closing(&mut a), "the window stays open");
    let Some(Dialog::Confirm { text, .. }) = a.dialogs.front() else {
        panic!("a question");
    };
    assert!(text.contains("Stop it and close"), "{text}");
    let d = a.dialogs.pop_front().expect("the question");
    a.answered(d, true, false);
    let mut closed = false;
    for _ in 0..200 {
        a.settle();
        if window_commands(&mut a, false).contains(&egui::ViewportCommand::Close) {
            closed = true;
            break;
        }
    }
    assert!(closed, "the window closes");
    assert!(!a.running);
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::PowerDown)));
    // The close that follows goes through.
    assert!(!window_commands(&mut a, true).contains(&egui::ViewportCommand::CancelClose));
}

#[test]
fn closing_with_unsaved_changes_asks_first_even_behind_a_dialog() {
    let f = FakeSystem::default();
    let mut a = app_with(&f);
    a.scenario = script("card: 00 84 00 00 08\n");
    a.scenario_modified = true;
    a.dialogs.push_back(Dialog::About);
    assert!(frame_closing(&mut a), "the window stays open");
    assert!(
        matches!(
            a.dialogs.front(),
            Some(Dialog::Confirm {
                what: dialogs::Confirm::QuitDiscarding,
                ..
            })
        ),
        "the question comes first"
    );
    assert!(
        matches!(a.dialogs.back(), Some(Dialog::About)),
        "About waits behind it"
    );
    // Asked once, however many times the person clicks.
    frame_closing(&mut a);
    assert_eq!(a.dialogs.len(), 2);
}

// ------------------------------------------------------- a window that doesn't show

/// One pass as eframe runs it for a window that doesn't show when `minimized`: `App::logic`
/// alone, no frame. What the window asks of its viewport. `closing`: the person closes it (from
/// the taskbar, when minimized).
fn unseen_pass(
    a: &mut ApduStudio,
    ctx: &egui::Context,
    minimized: bool,
    closing: bool,
) -> Vec<egui::ViewportCommand> {
    let mut input = egui::RawInput::default();
    let info = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    info.minimized = Some(minimized);
    info.occluded = Some(false);
    if closing {
        info.events.push(egui::ViewportEvent::Close);
    }
    let out = ctx.run_logic(&input, |ctx| a.unseen(ctx));
    out.viewport_commands.into_values().flatten().collect()
}

/// Passes of a minimized window until the agent's call is answered: its answer, and what the
/// window asked of its viewport meanwhile.
fn unseen_reply(
    a: &mut ApduStudio,
    ctx: &egui::Context,
    rx: &std::sync::mpsc::Receiver<serde_json::Value>,
) -> (crate::mcp::Reply, Vec<egui::ViewportCommand>) {
    let end = Instant::now() + Duration::from_secs(10);
    let mut commands = Vec::new();
    loop {
        commands.extend(unseen_pass(a, ctx, true, false));
        if let Ok(v) = rx.try_recv() {
            return (crate::mcp::Reply::from_json(&v), commands);
        }
        assert!(Instant::now() < end, "never answered: {}", a.status);
        std::thread::sleep(Duration::from_millis(2));
    }
}

const FLASH: egui::ViewportCommand =
    egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational);

/// eframe draws no frame for a minimized window: an agent's call waited until the person opened
/// it again. It is answered all the same; a pass of a window that shows leaves it to the frame
/// that follows.
#[test]
fn a_minimized_window_answers_the_agents() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let ctx = egui::Context::default();
    let rx = a.agent_test_call("exchanges", serde_json::json!({}));
    unseen_pass(&mut a, &ctx, false, false);
    assert!(
        rx.try_recv().is_err(),
        "a window that shows answers in its frame"
    );
    let (r, _) = unseen_reply(&mut a, &ctx, &rx);
    assert!(!r.error, "{}", r.text);
    let read = [0x00, 0xB0, 0x00, 0x00, 0x04];
    let rx = a.agent_test_call("send", serde_json::json!({ "command": "00 B0 00 00 04" }));
    let (r, commands) = unseen_reply(&mut a, &ctx, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(
        f.sent().contains(&Sent::Transmit(read.to_vec())),
        "{:?}",
        f.sent()
    );
    assert!(
        commands.is_empty(),
        "a reading call asks nothing: {commands:?}"
    );
}

/// An approval asked in a minimized window flashes its taskbar button, once, and the window
/// stays down; the flashing stops when the agent gives up.
#[test]
fn a_minimized_window_flashes_for_an_approval_and_stays_down() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let ctx = egui::Context::default();
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    let end = Instant::now() + Duration::from_secs(10);
    let mut commands = Vec::new();
    while !a.dialogs.front().is_some_and(|d| d.is_agent()) {
        assert!(Instant::now() < end, "no approval asked: {}", a.status);
        commands.extend(unseen_pass(&mut a, &ctx, true, false));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(commands, [FLASH]);
    assert!(
        unseen_pass(&mut a, &ctx, true, false).is_empty(),
        "one flash for one question"
    );
    a.agent_test_cancel();
    let (r, commands) = unseen_reply(&mut a, &ctx, &rx);
    assert!(r.error, "{}", r.text);
    assert_eq!(
        commands,
        [egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Reset
        )]
    );
    assert_eq!(transmits(&f), 0, "nothing went to the card");
}

/// A run goes on in a minimized window, to its end, at the pace of a window that shows.
#[test]
fn a_run_goes_on_in_a_minimized_window() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let ctx = egui::Context::default();
    a.scenario = script(&"card: 00 84 00 00 08\n".repeat(30));
    a.start_run();
    a.settle();
    let end = Instant::now() + Duration::from_secs(10);
    let mut passes = 0;
    while a.running {
        assert!(Instant::now() < end, "the run never ended: {}", a.status);
        unseen_pass(&mut a, &ctx, true, false);
        passes += 1;
    }
    assert_eq!(transmits(&f), 30);
    // A hidden window's passes come every tenth of a second: each takes as long for the run
    // (`HIDDEN_SHARE`), where a shown window's frame takes a few milliseconds.
    assert!(passes <= 10, "{passes} passes for 30 commands");
}

/// Closed from the taskbar while minimized, a window with unsaved changes asked nothing: eframe
/// closed it. It opens now to ask; with nothing to ask, it closes.
#[test]
fn closing_a_minimized_window_with_unsaved_changes_opens_it_to_ask() {
    let f = FakeSystem::default();
    let ctx = egui::Context::default();
    let mut a = app_with(&f);
    a.scenario = script("card: 00 84 00 00 08\n");
    a.scenario_modified = true;
    let commands = unseen_pass(&mut a, &ctx, true, true);
    for c in [
        egui::ViewportCommand::CancelClose,
        egui::ViewportCommand::Minimized(false),
    ] {
        assert!(commands.contains(&c), "{c:?} in {commands:?}");
    }
    assert!(matches!(
        a.dialogs.front(),
        Some(Dialog::Confirm {
            what: dialogs::Confirm::QuitDiscarding,
            ..
        })
    ));

    let mut a = app_with(&f);
    let mut closed = false;
    for i in 0..200 {
        if unseen_pass(&mut a, &ctx, true, i == 0).contains(&egui::ViewportCommand::Close) {
            closed = true;
            break;
        }
        a.settle();
    }
    assert!(closed, "the window closes");
    assert!(a.dialogs.is_empty());
}

#[test]
fn f1_opens_the_help_and_f1_or_esc_closes_it() {
    let f = FakeSystem::default();
    let mut a = app_with(&f);
    frames_with_keys(&mut a, &[None, Some(egui::Key::F1), None]);
    assert!(a.help.open, "F1 opens");
    frames_with_keys(&mut a, &[Some(egui::Key::F1)]);
    assert!(!a.help.open, "F1 again closes");
    frames_with_keys(
        &mut a,
        &[Some(egui::Key::F1), None, Some(egui::Key::Escape)],
    );
    assert!(!a.help.open, "Esc closes");
}

#[test]
fn every_help_topic_draws_in_both_themes() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a.help.open = true;
    for topic in 0..help::TOPICS.len() {
        a.help.topic = topic;
        draw(&mut a, false, 2);
        draw_at(&mut a, true, 2, MIN_WINDOW_SIZE);
        assert!(a.help.open);
        assert_eq!(a.help.topic, topic, "the topic stays chosen");
    }
}

/// The help's topic list shows every topic at the default size (the last two were below its
/// fold, with no sign of them).
#[test]
fn the_help_lists_every_topic_at_the_default_size() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a.help.open = true;
    a.help.topic = 13;
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 3, WINDOW_SIZE);
        for t in help::TOPICS {
            assert!(
                drawn.contains(&format!("\n{}\n", t.title)),
                "{} hidden:\n{drawn}",
                t.title
            );
        }
    }
}

/// The options' names each hold on one line beside what they do (in a 150 pt column, "--show
/// help|about|approval" wrapped and "--response-buffer N" ran into its meaning).
#[test]
fn the_help_s_options_hold_on_one_line() {
    let f = crate::demo::system();
    let mut a = ApduStudio::create(opts(), f.opener());
    a.settle();
    a.help.open = true;
    a.help.topic = help::TOPICS
        .iter()
        .position(|t| t.title == "Command line options")
        .unwrap();
    let mut d = Driven::new();
    for _ in 0..3 {
        d.frame(&mut a, 0.05, Vec::new());
    }
    let line = d.find("--demo")[0].height();
    for name in [
        "--show help|about|approval",
        "--response-buffer N",
        "--command-buffer N",
    ] {
        let at = d.find(name);
        assert_eq!(at.len(), 1, "{name}");
        assert!(at[0].height() <= line + 0.5, "{name} wraps: {:?}", at[0]);
    }
}

#[test]
fn the_help_search_picks_a_matching_topic() {
    let f = FakeSystem::default();
    let mut a = app_with(&f);
    a.help.open = true;
    a.help.topic = 0;
    a.help.query = "EscapeCommandEnable".into();
    draw(&mut a, false, 2);
    assert_eq!(
        help::TOPICS.get(a.help.topic).map(|t| t.title),
        Some("CCID escape")
    );
    // Nothing found: the topic list is empty and drawing still works.
    a.help.query = "no such words anywhere".into();
    draw(&mut a, true, 2);
    assert!(a.help.open);
}

/// The help's task prompts show filled with their defaults, each with a Copy button that
/// copies it whole.
#[test]
fn the_help_s_prompts_show_filled_and_copy_whole() {
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    ctx.enable_accesskit();
    let mut time = 0.0;
    let mut copied = Vec::new();
    let mut frame = |events: Vec<egui::Event>| {
        time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 1200.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default_margins().show(ui, |ui| {
                let p = widgets::Palette::of_ui(ui);
                help::block_ui(ui, &help::Block::Prompts, &p);
            });
        });
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                copied.push(t.clone());
            }
        }
        out
    };
    let out = frame(Vec::new());
    let prompts = crate::mcp::prompts::PROMPTS;
    let mut copy = places(&out, "Copy");
    copy.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert_eq!(copy.len(), prompts.len(), "a Copy button for each prompt");
    for p in prompts {
        assert_eq!(places(&out, &p.shown()).len(), 1, "{} shown filled", p.name);
    }
    let at = copy[2].center();
    frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    let out = frame(Vec::new());
    assert_eq!(
        places(&out, "Copied"),
        vec![copy[2]],
        "the third says Copied"
    );
    drop(frame);
    assert_eq!(copied, [prompts[2].shown()]);
}

// ----------------------------------------------------------------- version

#[test]
fn the_version_comes_from_cargo_and_names_the_build() {
    assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
    let line = version_line();
    assert!(
        line.starts_with(&format!("ApduStudio {} (", APP_VERSION)),
        "{line}"
    );
    match BUILD_COMMIT.map(str::trim).filter(|c| !c.is_empty()) {
        // CI sets the commit: its first seven digits.
        Some(c) => assert_eq!(build_label(), c.get(..7).unwrap_or(c)),
        None => assert_eq!(build_label(), "local build"),
    }
}

#[test]
fn about_shows_the_version_build_and_where_things_are_kept() {
    let f = FakeSystem::default();
    let mut o = opts();
    o.settings = Some(std::path::PathBuf::from("settings-here.toml"));
    let mut a = ApduStudio::create(o, f.opener());
    a.settle();
    let rows = dialogs::about_rows(&a);
    let get = |name: &str| {
        rows.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    assert_eq!(get("Version"), APP_VERSION);
    assert_eq!(get("Build"), build_label());
    assert_eq!(get("Licence"), crate::LICENSE);
    // As the system writes its name: "Windows (x86_64)".
    let system = get("System");
    assert!(
        system.ends_with(&format!(" ({})", std::env::consts::ARCH)),
        "{system}"
    );
    assert!(system.starts_with(|c: char| c.is_uppercase()) || system.starts_with("macOS"));
    assert_eq!(get("Settings"), "settings-here.toml");
    assert!(get("Log file").ends_with("ApduStudio.log"));

    // Opened from the help, drawn, and closed with Enter.
    a.dialogs.push_back(dialogs::Dialog::About);
    draw(&mut a, false, 2);
    assert_eq!(a.dialogs.len(), 1, "it stays until answered");
    frames_with_keys(&mut a, &[Some(egui::Key::Enter)]);
    assert!(a.dialogs.is_empty(), "Enter closes it");

    // A long path is cut from its start, its end in view, rather than the dialog widened to the
    // window's edge; the Licence isn't in monospace as a path is.
    let long = format!("{}settings-here.toml", "folder/".repeat(40));
    a.opts.settings = Some(std::path::PathBuf::from(&long));
    a.dialogs.push_back(dialogs::Dialog::About);
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let out = d.last.as_ref().unwrap();
    let update = out.platform_output.accesskit_update.as_ref().unwrap();
    let cut: Vec<_> = update
        .nodes
        .iter()
        .filter_map(|(_, n)| n.value().or(n.label()))
        .filter(|t| t.starts_with('…') && t.ends_with("settings-here.toml"))
        .collect();
    assert!(!cut.is_empty(), "the path cut from its start");
    let shown = d.find(cut[0]);
    assert_eq!(shown.len(), 1);
    assert!(shown[0].width() <= 410.0, "{:?}", shown[0]);
}

// ----------------------------------------------------------------- reader info, UID

#[test]
fn reader_info_without_a_connection_opens_a_direct_one_for_it() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.attribute(reader::Attribute::VendorName, b"ACME\0");
    let mut a = app_with(&f);
    assert!(!a.card_open);
    a.do_reader_info();
    a.settle();
    let note = last_reading(&a);
    assert!(
        note.contains("through a direct connection opened for it"),
        "{note}"
    );
    assert!(note.contains("Vendor ACME"), "{note}");
    let sent = f.sent();
    assert!(sent.contains(&Sent::Connect {
        reader: READER.into(),
        share: Share::Direct,
        proto: Proto::Any
    }));
    assert_eq!(
        sent.last(),
        Some(&Sent::Disconnect(Disp::Leave)),
        "closed, leaving the card as it is"
    );
    assert!(!a.card_open, "the window's connection state is unchanged");
}

/// In Direct mode the connection is the reader's: Transmit says so instead of failing the
/// reader thread (pcsc panics on a direct transmit), and the connection stays open.
/// The reader watch's look, now.
fn look_at_reader(a: &mut ApduStudio) {
    a.last_presence_check = None;
    a.watch_reader();
    a.settle();
}

#[test]
fn a_direct_connection_takes_no_card_out_and_has_no_protocol() {
    // Windows can't read the state of a reader a Direct connection holds
    // (SCARD_STATE_UNAVAILABLE): that isn't a card taken out.
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    look_at_reader(&mut a);
    a.do_connect(Share::Direct, Proto::Any);
    a.settle();
    assert!(a.card_open, "connected: {}", a.status);
    let note = last_note(&a);
    assert!(
        note.starts_with(&format!(
            "Connected to {READER} (Direct, protocol undefined)"
        )),
        "{note}"
    );
    let n = a.transcript.len();
    look_at_reader(&mut a);
    look_at_reader(&mut a);
    assert_eq!(
        a.transcript.len(),
        n,
        "nothing noted: {:?}",
        a.transcript.notes(Level::Info)
    );
    assert!(!a.card_removed, "{}", a.status);
    a.do_disconnect(Disp::Leave);
    a.settle();
    let n = a.transcript.len();
    look_at_reader(&mut a);
    assert_eq!(a.transcript.len(), n, "the card never went: no card put in");
}

#[test]
fn refresh_and_connect_open_the_service_again_once_it_stopped() {
    // Windows stops its service when the last reader goes, and starts it again with the next:
    // the window's old context fails (SCARD_E_SERVICE_STOPPED).
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    f.stop_service();
    a.refresh_readers();
    a.settle();
    assert_eq!(a.readers, [READER], "{}", a.status);
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
    f.stop_service();
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "{}", a.status);
}

#[test]
fn readers_that_cant_be_listed_say_why_not_that_there_is_none() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    f.stop_service();
    f.state.lock().unwrap().open_error = Some(Error::NoService);
    a.refresh_readers();
    a.settle();
    assert!(a.readers.is_empty());
    let m = messages(&a);
    assert!(
        m.iter()
            .any(|m| m.starts_with("Can't list the readers: The smart card service stopped")),
        "{m:?}"
    );
    assert!(
        !m.iter().any(|m| m.contains("No smart card reader")),
        "{m:?}"
    );
}

#[test]
fn transmit_on_a_direct_connection_says_why_and_keeps_the_connection() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.do_connect(Share::Direct, Proto::Any);
    a.settle();
    assert!(a.card_open, "connected: {}", a.status);
    a.command_text = "00 84 00 00 08".into();
    a.do_transmit();
    a.settle();
    assert_eq!(transmits(&f), 0, "nothing went to the card");
    let (reply, _) = last_reply(&a).expect("the command shows, with why it didn't go");
    assert_eq!(reply, Err(card::DIRECT.to_string()));
    assert!(a.card_open, "still connected");
    assert!(
        !messages(&a).iter().any(|m| m.contains("reader thread")),
        "{:?}",
        messages(&a)
    );
}

#[test]
fn uid_sends_pc_sc_get_data_and_reads_the_answer() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&card::GET_UID, &[0x04, 0xA2, 0x3B, 0x1C, 0x90, 0x00]);
    let mut a = connected(&f);
    a.do_get_uid();
    a.settle();
    assert_eq!(
        f.sent().last(),
        Some(&Sent::Transmit(card::GET_UID.to_vec()))
    );
    assert!(last_note(&a).contains("04 A2 3B 1C"), "{}", last_note(&a));
}

/// Card info through a PC/SC reader: the connected card's ATR, then GET DATA for its UID; the
/// log keeps it.
#[test]
fn card_info_through_a_pc_sc_reader_gives_the_atr_and_the_uid() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&card::GET_UID, &[0x04, 0xA2, 0x3B, 0x1C, 0x90, 0x00]);
    let mut a = connected(&f);
    let dir = std::env::temp_dir().join(format!("apdu-studio-card-info-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let logp = dir.join("card-info.log");
    a.log = Some(Journal::create(&logp).expect("log"));
    a.do_card_info();
    a.settle();
    a.log = None;
    assert_eq!(
        f.sent().last(),
        Some(&Sent::Transmit(card::GET_UID.to_vec()))
    );
    let notes = a.transcript.notes(Level::Info);
    let info = &notes[notes.len() - 2];
    assert!(
        info.starts_with(&format!("Card info, {READER}: what PC/SC passes on")),
        "{info}"
    );
    assert!(
        info.ends_with(&format!("ATR {}", scenario::hex_spaced(&ATR))),
        "{info}"
    );
    assert!(last_note(&a).contains("04 A2 3B 1C"), "{}", last_note(&a));
    let log = std::fs::read_to_string(&logp).unwrap();
    assert!(
        log.contains(&format!("info    Card info, {READER}")),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    // Without a connection: none to read it through.
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.do_card_info();
    a.settle();
    assert_eq!(f.sent().len(), 0, "{:?}", f.sent());
}

/// Serves a JavaScript run until it ends, answering its forms with `answer`.
/// Runs the open script to its end, `answer` filling its forms (None cancels). Returns what
/// each form offered: its fields' names and texts.
fn run_js_to_end(
    a: &mut ApduStudio,
    answer: &dyn Fn(&str) -> Option<String>,
) -> Vec<Vec<(String, String)>> {
    a.start_js_run();
    a.settle();
    let mut offered = Vec::new();
    for _ in 0..2000 {
        if !a.running {
            return offered;
        }
        a.step_js(false);
        a.settle();
        if let Some(Dialog::Form { .. }) = a.dialogs.front() {
            let Some(Dialog::Form {
                fields,
                mut texts,
                reply,
                ..
            }) = a.dialogs.pop_front()
            else {
                unreachable!()
            };
            offered.push(
                fields
                    .iter()
                    .zip(&texts)
                    .map(|(f, t)| (f.name.clone(), t.clone()))
                    .collect(),
            );
            let mut ok = true;
            for (f, t) in fields.iter().zip(texts.iter_mut()) {
                match answer(&f.name) {
                    Some(v) => *t = v,
                    None => ok = false,
                }
            }
            a.form_answered(fields, texts, reply, ok);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the JavaScript run never finished");
}

fn js_script(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("apdustudio-app-js-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.js");
    std::fs::write(&p, source).unwrap();
    p
}

#[test]
fn a_javascript_script_runs_in_the_window() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00]);
    f.answer(&[0x00, 0xB0, 0x00, 0x00, 0x02], &[0x6A, 0x82]);
    let mut a = connected(&f);
    let p = js_script(
        "run",
        r#"
import { reader, step, expect } from "apdustudio";
import { prompt } from "apdustudio/ui";
export const meta = { description: "Selects the MF" };
export const params = { file: { label: "File", type: "hex", bytes: 2, default: "3F 00" } };
export default function ({ file }) {
  step("Select");
  reader().send("00A40000 02" + Array.from(file, (b) => b.toString(16).padStart(2, "0")).join("")).expect("90 00");
  const n = prompt("How many?", { name: "n", type: "number" });
  expect(n).toBe(2);
  console.warn("read next");
  reader().send("00B0000002").expect("90 00");
}
"#,
    );
    a.open_path(p.clone());
    let js = a.js.as_ref().expect("a script open");
    assert_eq!(js.meta.description, "Selects the MF");
    assert_eq!(js.fields.len(), 1);
    assert!(js.error.is_none(), "{:?}", js.error);
    let offered = run_js_to_end(&mut a, &|name| match name {
        "file" => Some("3F00".into()),
        "n" => Some("2".into()),
        _ => None,
    });
    let form = |name: &str, text: &str| vec![(name.to_string(), text.to_string())];
    assert_eq!(
        offered,
        [form("file", "3F 00"), form("n", "")],
        "the default"
    );
    let notes = a.transcript.notes(Level::Info);
    assert!(notes.iter().any(|n| n == "Step: Select"), "{notes:?}");
    assert!(
        notes.iter().any(|n| n.starts_with("Check passed: toBe 2")),
        "{notes:?}"
    );
    assert!(
        messages(&a).iter().any(|m| m == "read next"),
        "{:?}",
        messages(&a)
    );
    assert!(
        messages(&a)
            .iter()
            .any(|m| m.starts_with("ExpectationError: [2] expected 90 00")),
        "{:?}",
        messages(&a)
    );
    // The second command's answer failed its expectation, after it arrived.
    assert!(matches!(last_reply(&a), Some((Ok(_), Verdict::Failed(_)))));
    assert!(
        a.status.starts_with("Run stopped: ExpectationError"),
        "{}",
        a.status
    );
    assert_eq!(a.js.as_ref().unwrap().steps, ["Select"]);
    assert!(a.js.as_ref().unwrap().failure.is_some());
    // The values given are offered again; cancelling the form doesn't run it.
    let offered = run_js_to_end(&mut a, &|_| None);
    assert_eq!(offered, [form("file", "3F00")], "the value given");
    assert!(
        a.status
            .starts_with("Not run: the parameters were cancelled"),
        "{}",
        a.status
    );
    // A mistake shows when the script is opened.
    std::fs::write(&p, "export default function () { let x = ; }\n").unwrap();
    a.open_path(p.clone());
    assert!(
        a.js.as_ref()
            .unwrap()
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with("SyntaxError")),
        "{:?}",
        a.js.as_ref().unwrap().error
    );
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn a_decoded_answer_and_its_plain_command_are_in_the_detail() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&[0x00, 0xB2, 0x01, 0x3C, 0x02], &[0x05, 0xC0, 0x90, 0x00]);
    let mut a = connected(&f);
    let p = js_script(
        "decoded",
        r#"
import { reader, Bits } from "apdustudio";
function record(d) {
  const b = new Bits(d);
  return { name: "Record", children: [b.field("Count", 8), b.field("Flags", 2, { 3: "Both" })] };
}
export default function () {
  reader().send("00 B2 01 3C 02", { decode: record, plain: "00 B2 01 3C 00" });
}
"#,
    );
    a.open_path(p.clone());
    run_js_to_end(&mut a, &|_| None);
    let e = a
        .transcript
        .entries()
        .rfind(|e| matches!(e.body, Body::Exchange { .. }))
        .expect("an exchange");
    let Body::Exchange { plain, decoded, .. } = &e.body else {
        unreachable!()
    };
    assert_eq!(plain.as_deref(), Some(&[0x00, 0xB2, 0x01, 0x3C, 0x00][..]));
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].source, [0x05, 0xC0]);
    let text = super::detail::detail_text(e);
    assert!(
        text.starts_with("Plain command: 00 B2 01 3C 00\n"),
        "{text}"
    );
    assert!(
        text.contains("\nCommand as sent: 00 B2 01 3C 02\n"),
        "{text}"
    );
    // The script's tree reads the answer's data, in place of BER-TLV.
    assert!(text.contains("2 bytes, decoded by the script"), "{text}");
    assert!(text.contains("bits 8 to 9"), "{text}");
    assert!(text.contains("Flags"), "{text}");
    assert!(text.contains("Both"), "{text}");
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn a_form_asks_in_one_dialog_and_shown_values_open_in_the_detail() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let p = js_script(
        "show",
        r#"
import { Bits, bytes, expect } from "apdustudio";
import { show, form } from "apdustudio/ui";
export default function () {
  const v = form("Holder", { name: { label: "Name" }, pin: { type: "hex", bytes: 2 } });
  expect(v.name).toBe("Ann");
  show("plain words", "Said");
  const d = bytes("A5");
  show({ name: "R", children: [new Bits(d).field("X", 4, "ten")] }, { title: "Record", bytes: d });
}
"#,
    );
    a.open_path(p.clone());
    run_js_to_end(&mut a, &|name| match name {
        "name" => Some("Ann".into()),
        "pin" => Some("1234".into()),
        _ => None,
    });
    assert!(a.status.starts_with("Run finished"), "{}", a.status);
    let notes = a.transcript.notes(Level::Info);
    assert!(notes.iter().any(|n| n == "Said\nplain words"), "{notes:?}");
    // The tree is selected: the detail shows it.
    let id = a.transcript.selected.expect("the shown tree selected");
    let e = a.transcript.entries().find(|e| e.id == id).unwrap();
    assert!(e.body.has_detail());
    let text = super::detail::detail_text(e);
    assert!(text.starts_with("Record: A5\n"), "{text}");
    assert!(text.contains("bits 0 to 3"), "{text}");
    assert!(text.contains("ten"), "{text}");
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn registered_decoders_decode_the_exchanges_typed_by_hand() {
    let dir = std::env::temp_dir().join(format!("apdustudio-app-decoders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let module = dir.join("records.js");
    std::fs::write(
        &module,
        r#"
import { Bits, hex } from "apdustudio";
export function decode(exchange, context) {
  if (exchange.command[1] !== 0xB2 || !exchange.data.length) return null;
  const b = new Bits(exchange.data);
  return { name: `Record ${context.record} of SFI ${context.sfi} in ${hex(context.application)}`, children: [b.field("Kind", 4)] };
}
"#,
    )
    .unwrap();
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&[0x00, 0xA4, 0x04, 0x00, 0x02, 0xF0, 0x41], &[0x90, 0x00]);
    f.answer(&[0x00, 0xB2, 0x02, 0x1C, 0x01], &[0xA0, 0x90, 0x00]);
    let mut a = connected(&f);
    a.settings.decoders = vec![module.display().to_string()];
    a.start_decoders();
    for line in ["00A4040002F041", "00B2021C01"] {
        a.command_text = line.into();
        a.do_transmit();
        a.settle();
    }
    let decoded = |a: &ApduStudio| {
        a.transcript.entries().rev().find_map(|e| match &e.body {
            Body::Exchange { decoded, .. } if !decoded.is_empty() => Some(e.clone()),
            _ => None,
        })
    };
    let mut found = None;
    for _ in 0..500 {
        a.feed_decoders();
        found = decoded(&a);
        if found.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let e = found.expect("the record decoded");
    assert_eq!(a.decoders.status[0].error, None);
    let text = super::detail::detail_text(&e);
    assert!(text.contains("1 byte, decoded by records.js"), "{text}");
    assert!(text.contains("Record 2 of SFI 3 in F0 41"), "{text}");
    assert!(text.contains("bits 0 to 3"), "{text}");
    // Without the decoder, the exchanges have their trees no more.
    a.settings.decoders.clear();
    a.start_decoders();
    assert!(decoded(&a).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With decoders that failed, one with a long name, the error took a grid's middle column a few
/// letters wide, and the window grew past the screen. Each error now runs across the window
/// under its decoder, and the window stays on the screen, at the smallest size, in both themes.
#[test]
fn the_decoders_window_shows_errors_across_and_stays_on_the_screen() {
    use crate::js::decoders::Status;
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let error = "SyntaxError: unexpected token in expression: 'export default function \
                 decode(exchange, context) {' at line 12, column 7";
    a.settings.decoders = (0..12)
        .map(|i| format!("C:\\Tools\\ApduStudio\\decoders\\campaign-of-december-records-{i}.js"))
        .collect();
    a.decoders.status = a
        .settings
        .decoders
        .iter()
        .map(|m| Status {
            name: m.clone(),
            error: Some(error.into()),
        })
        .collect();
    a.settings.libraries = vec![std::path::PathBuf::from(
        "C:\\Tools\\ApduStudio\\libraries\\personalisation-campaign-of-december",
    )];
    a.decoders.open = true;
    let ctx = egui::Context::default();
    widgets::apply_style(&ctx);
    let [w, h] = MIN_WINDOW_SIZE;
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        ctx.set_theme(theme);
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| a.frame(ui));
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let window = ctx
            .memory(|m| m.area_rect(egui::Id::new("decoders")))
            .expect("the Decoders window");
        assert!(
            window.top() >= 0.0 && window.bottom() <= h,
            "{theme:?}: {window:?}"
        );
        fn galleys(shape: &egui::Shape, out: &mut Vec<std::sync::Arc<egui::Galley>>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| galleys(s, out)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        shapes.iter().for_each(|s| galleys(&s.shape, &mut all));
        let shown = all
            .iter()
            .find(|g| g.text() == error)
            .expect("the first decoder's error");
        assert!(
            shown.rows.len() <= 4 && shown.size().x > 250.0,
            "{theme:?}: {} rows, {} wide",
            shown.rows.len(),
            shown.size().x
        );
        assert!(all
            .iter()
            .any(|g| g.text() == "Fix the module, then Reload."));
    }
}

#[test]
fn a_javascript_script_sends_many_commands_in_a_frame() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(
        &[0x00, 0x84, 0x00, 0x00, 0x08],
        &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
    );
    let mut a = connected(&f);
    let p = js_script(
        "pace",
        r#"
import { reader, apdu } from "apdustudio";
export default function () {
  for (let i = 0; i < 60; i++) reader().send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00");
}
"#,
    );
    a.open_path(p);
    let before = transmits(&f);
    a.start_js_run();
    a.settle();
    // Frames as the window runs them: the reader thread's answers, then the script, then
    // drawing, which the pause stands for.
    let mut frames = 0;
    while a.running && frames < 1000 {
        a.pump();
        a.step_js(false);
        frames += 1;
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!a.running, "the run never finished");
    assert_eq!(transmits(&f) - before, 60);
    assert!(
        a.transcript
            .notes(Level::Info)
            .iter()
            .any(|n| n.contains("Result: 60 commands, 60 passed")),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    // A frame or two per command before (60 to 120): a frame now serves many. The bound
    // leaves room for a loaded machine.
    assert!(frames < 60, "{frames} frames for 60 commands");
}

#[test]
fn a_javascript_script_with_several_readers_asks_them_and_runs() {
    const SAM: &str = "Test SAM 1";
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader(SAM, &[0x3B, 0x8F]);
    f.answer(
        &[0x00, 0x84, 0x00, 0x00, 0x08],
        &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00],
    );
    f.answer_in(
        SAM,
        &[0x00, 0x88, 0x00, 0x00, 0x08, 1, 2, 3, 4, 5, 6, 7, 8, 0x00],
        &[0xC1, 0x90, 0x00],
    );
    let mut a = connected(&f);
    let p = js_script(
        "readers",
        r#"
import { reader, apdu, expect } from "apdustudio";
export const meta = { readers: ["card", "sam"] };
export default function () {
  const challenge = reader("card").send(apdu(0x00, 0x84, 0x00, 0x00, null, 8)).expect("90 00").data;
  reader("sam").send(apdu(0x00, 0x88, 0x00, 0x00, challenge, 0)).expect("90 00");
  expect(reader("sam").name).toBe("Test SAM 1");
  reader("sam").reconnect();
}
"#,
    );
    a.open_path(p.clone());
    assert_eq!(
        a.js.as_ref().map(|j| j.meta.readers.clone()),
        Some(vec!["card".to_string(), "sam".to_string()])
    );
    // The form offers the connected card's reader for the first alias, the others for the
    // second, the only other one first.
    let offered = std::cell::RefCell::new(Vec::new());
    a.start_js_run();
    a.settle();
    for _ in 0..500 {
        a.step_js(false);
        a.settle();
        if let Some(Dialog::Form { fields, texts, .. }) = a.dialogs.front() {
            for (f, t) in fields.iter().zip(texts) {
                offered
                    .borrow_mut()
                    .push((f.name.clone(), f.label.clone(), t.clone()));
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        offered.into_inner(),
        vec![
            (
                "reader:card".to_string(),
                "Reader for \"card\"".to_string(),
                READER.to_string()
            ),
            (
                "reader:sam".to_string(),
                "Reader for \"sam\"".to_string(),
                SAM.to_string()
            ),
        ]
    );
    let Some(Dialog::Form {
        fields,
        texts,
        reply,
        ..
    }) = a.dialogs.pop_front()
    else {
        panic!("no form");
    };
    a.form_answered(fields, texts, reply, true);
    for _ in 0..2000 {
        if !a.running {
            break;
        }
        a.step_js(false);
        a.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!a.running, "the run never finished");
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
    let via: Vec<Option<(String, String)>> = a
        .transcript
        .entries()
        .filter_map(|e| match &e.body {
            Body::Exchange { via, .. } => {
                Some(via.as_ref().map(|v| (v.alias.clone(), v.reader.clone())))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        via,
        vec![
            Some(("card".to_string(), READER.to_string())),
            Some(("sam".to_string(), SAM.to_string())),
        ]
    );
    assert_eq!(f.sent_to(SAM).len(), 1);
    let notes = a.transcript.notes(Level::Info).join("\n");
    assert!(
        notes.contains("card is Test Reader 0, ATR 3B 02 14 50; sam is Test SAM 1"),
        "{notes}"
    );
    assert!(
        notes.contains("sam reconnected (reset), ATR 3B 8F"),
        "{notes}"
    );
    // The SAM's reader is disconnected at the end; the card stays connected.
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Leave)));
    assert!(a.card_open);
    // The choice is remembered for the script.
    assert_eq!(
        a.settings.script_readers,
        vec![(p.clone(), "sam".to_string(), SAM.to_string())]
    );
    // With no other reader, the run doesn't start, and says why.
    let alone = FakeSystem::with_card(READER, &ATR);
    let mut b = connected(&alone);
    b.open_path(p.clone());
    run_js_to_end(&mut b, &|_| None);
    assert!(
        b.status.contains(
            "the script uses 2 readers (card, sam), and this computer has 0 other than Test Reader 0"
        ),
        "{}",
        b.status
    );
    if let Some(d) = p.parent() {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Evaluates `code` in the console, frames going as in the window; `stop_after` frames, Esc.
fn console_eval(a: &mut ApduStudio, code: &str, stop_after: Option<usize>) {
    a.console.text = code.into();
    a.eval_console();
    for frame in 0..2000 {
        if !a.running {
            return;
        }
        a.pump();
        a.step_js(stop_after == Some(frame));
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the entry never ended: {code}");
}

#[test]
fn the_javascript_console_uses_the_card_and_keeps_its_variables() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut a = connected(&f);
    let before = transmits(&f);
    console_eval(&mut a, "let c = reader().send('0084000008')", None);
    console_eval(&mut a, "c.data", None);
    assert_eq!(transmits(&f) - before, 1);
    assert_eq!(
        last_reply(&a).map(|(r, _)| r),
        Some(Ok(vec![1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]))
    );
    assert_eq!(
        a.transcript.notes(Level::Console),
        ["let c = reader().send('0084000008')", "c.data"]
    );
    assert_eq!(last_note(&a), "← 01 02 03 04 05 06 07 08");
    console_eval(&mut a, "console.log('twice', 2 * c.data.length)", None);
    assert_eq!(last_note(&a), "twice 16");
    console_eval(&mut a, "c.nothing.at.all", None);
    let errors = a.transcript.notes(Level::Error);
    assert!(
        errors.last().is_some_and(|e| e.starts_with("TypeError")),
        "{errors:?}"
    );
    // Esc stops an entry; the console goes on.
    console_eval(&mut a, "for (;;) {}", Some(20));
    assert_eq!(
        a.transcript
            .notes(Level::Warning)
            .last()
            .map(String::as_str),
        Some("Stopped")
    );
    console_eval(&mut a, "c.data.length", None);
    assert_eq!(last_note(&a), "← 8");
    // Reset forgets the variables.
    a.reset_console();
    console_eval(&mut a, "typeof c", None);
    assert_eq!(last_note(&a), "← \"undefined\"");
    // An entry with no card connected says so, as a script does.
    a.do_disconnect(Disp::Leave);
    a.settle();
    console_eval(&mut a, "reader().send('0084000008')", None);
    let errors = a.transcript.notes(Level::Error);
    assert!(
        errors
            .last()
            .is_some_and(|e| e.contains(card::NO_CONNECTION)),
        "{errors:?}"
    );
    assert!(!a.running);
}

#[test]
fn the_command_line_switches_to_javascript_and_evaluates() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    let js = d.find("JS");
    assert_eq!(js.len(), 1, "the JS switch");
    d.click(&mut a, js[0].center());
    assert!(a.console.on);
    assert!(d.find("Transmit").is_empty());
    a.console.text = "1 + 2".into();
    d.frame(&mut a, 0.05, Vec::new());
    let eval = d.find("Evaluate");
    assert_eq!(eval.len(), 1, "the Evaluate button");
    d.click(&mut a, eval[0].center());
    for _ in 0..200 {
        if !a.running {
            break;
        }
        d.frame(&mut a, 0.02, Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(last_note(&a), "← 3");
    assert!(a.console.text.is_empty());
    let focused = |d: &Driven| d.ctx.memory(|m| m.has_focus(view::js_line_id()));
    assert!(focused(&d), "the line keeps the focus");

    // Esc stops an entry, and takes the focus from text fields: the line takes it back, so
    // the next entry can be typed at once.
    a.console.text = "for (;;) {}".into();
    d.frame(&mut a, 0.05, Vec::new());
    d.click(&mut a, d.find("Evaluate")[0].center());
    assert!(a.running);
    let esc = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    d.frame(&mut a, 0.05, vec![esc]);
    for _ in 0..200 {
        if !a.running {
            break;
        }
        d.frame(&mut a, 0.02, Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!a.running);
    assert_eq!(
        a.transcript
            .notes(Level::Warning)
            .last()
            .map(String::as_str),
        Some("Stopped")
    );
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    assert!(focused(&d), "the line takes the focus back after Esc");
}

// ----------------------------------------------------------------- agents

/// Serves the agent's call until its reply comes.
fn agent_reply(
    a: &mut ApduStudio,
    rx: &std::sync::mpsc::Receiver<serde_json::Value>,
) -> crate::mcp::Reply {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        a.pump();
        a.serve_agents();
        if let Ok(v) = rx.try_recv() {
            return crate::mcp::Reply::from_json(&v);
        }
        assert!(
            Instant::now() < end,
            "the agent's call never ended: {}",
            a.status
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn agent(a: &mut ApduStudio, tool: &str, args: serde_json::Value) -> crate::mcp::Reply {
    let rx = a.agent_test_call(tool, args);
    agent_reply(a, &rx)
}

/// `--demo --show approval` opens the approval an agent's VERIFY asks, over the connected demo
/// card, with no agent behind it: approving it sends nothing. Without `--demo`, the option is
/// said and left aside.
#[test]
fn a_sample_approval_shows_with_the_demo_only() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut o = opts();
    o.demo = true;
    o.show = Some(crate::Show::Approval);
    let mut a = ApduStudio::create(o, f.opener());
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        panic!("no approval shown: {}", a.status)
    };
    assert_eq!(ap.client, "An agent");
    assert_eq!(
        ap.commands
            .iter()
            .map(|c| c.apdu.clone())
            .collect::<Vec<_>>(),
        [vec![0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34]]
    );
    let before = f.sent().len();
    a.agent_answered(ap, true, false);
    a.settle();
    assert_eq!(f.sent().len(), before, "nothing is sent: {:?}", f.sent());

    let mut o = opts();
    o.show = Some(crate::Show::Approval);
    let a = ApduStudio::create(o, f.opener());
    assert!(a.dialogs.is_empty());
    assert!(
        a.transcript
            .entries()
            .any(|e| matches!(&e.body, Body::Note { text, .. } if text.contains("--demo only"))),
        "the option isn't said"
    );
}

/// Waits for the approval the agent's call asks, and answers it; returns its commands.
fn approve(a: &mut ApduStudio, ok: bool, session: bool) -> Vec<Vec<u8>> {
    let end = Instant::now() + Duration::from_secs(10);
    while !a.dialogs.front().is_some_and(|d| d.is_agent()) {
        assert!(Instant::now() < end, "no approval asked: {}", a.status);
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(2));
    }
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    let commands = ap.commands.iter().map(|c| c.apdu.clone()).collect();
    a.agent_answered(ap, ok, session);
    commands
}

/// A run that the reader thread's failure stops says so in the exchanges, not only in the
/// status bar.
#[test]
fn a_run_stopped_by_the_reader_thread_says_so() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.panic_on(&[0x00, 0xB0, 0x00, 0x00, 0x04]);
    let mut a = connected(&f);
    a.scenario = script("card: 00 B0 00 00 04\ncard: 00 84 00 00 08\n");
    run_to_end(&mut a);
    let m = messages(&a);
    assert!(
        m.iter().any(|n| n.starts_with("The reader thread failed")),
        "{m:?}"
    );
    assert!(m.iter().any(|n| n == "The run stopped there."), "{m:?}");
}

/// An agent's run in the window lists its script's steps, as yours does, and a command that
/// got no answer shows why, with no "FAIL: failed" after it.
#[test]
fn an_agent_s_run_shows_its_steps_and_why_a_command_got_no_answer() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let p = js_script(
        "agent-steps",
        r#"
import { reader, step } from "apdustudio";
export default function () {
  step("Select");
  reader().send("00 A4 04 00 06 F0 41 50 44 55 01");
  step("Read");
  reader().send("00 B0 00 00 02");
}
"#,
    );
    let from = a.transcript.len();
    f.answer(
        &[
            0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
        ],
        &[0x90, 0x00],
    );
    let r = agent(
        &mut a,
        "run",
        serde_json::json!({ "script": p.to_string_lossy() }),
    );
    let e = all_entries(&a)[from..].to_vec();
    let at = |what: &str| e.iter().position(|l| l == what);
    let (select, read) = (at("Step: Select"), at("Step: Read"));
    assert!(select.is_some() && read.is_some(), "{e:?}\n{}", r.text);
    assert!(select < read, "{e:?}");
    // The card leaves before the second command: it goes with no answer.
    let a2 = {
        let f2 = FakeSystem::with_card(READER, &ATR);
        f2.answer(
            &[
                0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
            ],
            &[0x90, 0x00],
        );
        f2.fail_next(
            crate::reader::fake::Op::Transmit,
            crate::reader::Error::RemovedCard,
        );
        let mut a2 = connected(&f2);
        let r = agent(
            &mut a2,
            "run",
            serde_json::json!({ "script": p.to_string_lossy() }),
        );
        assert!(r.text.contains("SCARD_W_REMOVED_CARD"), "{}", r.text);
        a2
    };
    let text = a2.transcript.to_text();
    assert!(
        text.contains("< (The card was taken out (SCARD_W_REMOVED_CARD, 0x80100069))\n"),
        "{text}"
    );
    assert!(!text.contains("FAIL"), "{text}");
}

/// A bug in an agent's call loses the connection the window lent it: the window says so, and
/// goes on serving.
#[test]
fn an_agent_call_that_panics_ends_the_connection_and_the_window_goes_on() {
    const READ: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x04];
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.panic_on(&READ);
    let mut a = connected(&f);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 B0 00 00 04" }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.starts_with(
            "send failed on an internal error of ApduStudio: a fake driver's bug on 00 B0 00 00 \
             04. The window goes on serving. The connection was closed"
        ),
        "{}",
        r.text
    );
    assert!(r.text.contains(crate::mcp::ISSUES), "{}", r.text);
    assert!(!a.card_open, "the window knows its connection ended");
    // The window goes on: the agent's next command connects again.
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(a.card_open, "connected again: {}", a.status);
}

/// A call that panics loses the agent's session, not the calls the window lent it: a command an
/// earlier call left unanswered is still the agent's, and its late answer is told to the agent.
#[test]
fn an_agent_s_late_answer_outlives_a_call_that_panics() {
    const PANICS: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x04];
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &[0x3B, 0x00]);
    f.hang_on(&HANGS);
    f.panic_on(&PANICS);
    let mut a = connected(&f);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 B0 00 00 02", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": "Other" }));
    assert!(!r.error, "{}", r.text);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 B0 00 00 04" }),
    );
    assert!(
        r.text.contains("failed on an internal error of ApduStudio"),
        "{}",
        r.text
    );

    f.release();
    let end = Instant::now() + Duration::from_secs(10);
    let r = loop {
        let r = agent(&mut a, "readers", serde_json::json!({}));
        if !r.text.contains("busy:") || Instant::now() > end {
            break r;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        r.text
            .contains("Test Reader 0 answered at last the command 00 B0 00 00 02"),
        "{}",
        r.text
    );
}

const VERIFY: [u8; 13] = [
    0x00, 0x20, 0x00, 0x80, 0x08, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
];

#[test]
fn an_agent_reads_through_the_window_s_connection_and_its_exchanges_show() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.command_text = "00 A4 00 00 02 7F 10".into();
    a.do_transmit();
    a.settle();

    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(
        !r.text.contains("Connected"),
        "the window's connection: {}",
        r.text
    );
    assert!(
        r.text.contains("< 01 02 03 04 05 06 07 08 90 00"),
        "{}",
        r.text
    );
    let connects = f
        .sent()
        .iter()
        .filter(|s| matches!(s, Sent::Connect { .. }))
        .count();
    assert_eq!(connects, 1, "the window's one connection");
    assert!(
        a.transcript
            .notes(Level::Info)
            .contains(&"Test Agent: send 00 84 00 00 08".to_string()),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    let (reply, _) = last_reply(&a).expect("the agent's exchange");
    assert_eq!(reply, Ok(vec![1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]));
    assert_eq!(a.agent_entries().len(), 1);
    assert!(a.card_open);

    // The person's exchanges too, with who sent each.
    let r = agent(&mut a, "exchanges", serde_json::json!({}));
    let list = r.data.as_ref().unwrap()["exchanges"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(list.len(), 2, "{}", r.text);
    assert_eq!(list[0]["source"], "window");
    assert_eq!(list[0]["command"], "00 A4 00 00 02 7F 10");
    assert_eq!(
        list[0]["verdict"], "passed",
        "judged as a run would: by its status word"
    );
    // The tool's shape without the window: the call that made it, every field.
    assert_eq!(list[1]["source"], "send");
    assert_eq!(list[1]["sw"], "9000");
    let keys = |e: &serde_json::Value| e.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&list[0]), keys(&list[1]));
    assert_eq!(list[0]["plain"], serde_json::Value::Null);
    // `from` as text, as the tool takes it without the window.
    let r = agent(&mut a, "exchanges", serde_json::json!({ "from": "1" }));
    assert!(!r.error, "{}", r.text);
    let next = r.data.as_ref().unwrap()["next"].clone();
    assert!(
        r.text
            .ends_with(&crate::mcp::next_line(next.as_u64().unwrap())),
        "the text says it too, for clients that show nothing else: {}",
        r.text
    );
    let r = agent(&mut a, "exchanges", serde_json::json!({ "from": next }));
    assert!(r.text.starts_with("No exchange from number"), "{}", r.text);
}

#[test]
fn a_command_that_doesnt_only_read_waits_for_the_person() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&VERIFY, &[0x63, 0xC3]);
    let mut a = connected(&f);
    let before = transmits(&f);

    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": scenario::hex_spaced(&VERIFY) }),
    );
    assert_eq!(approve(&mut a, false, false), vec![VERIFY.to_vec()]);
    let r = agent_reply(&mut a, &rx);
    assert!(r.error);
    assert!(
        r.text.contains("The person refused 00 20 00 80 08"),
        "{}",
        r.text
    );
    assert!(r.text.contains("VERIFY (00 20)"), "{}", r.text);
    assert_eq!(transmits(&f), before, "nothing sent");
    let refusals = messages(&a);
    assert_eq!(refusals.len(), 1, "said once: {refusals:?}");
    assert!(
        refusals[0].starts_with("Refused to Test Agent"),
        "{refusals:?}"
    );

    // Allowed for the session: this one goes, and the next VERIFY without asking.
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": scenario::hex_spaced(&VERIFY) }),
    );
    approve(&mut a, true, true);
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("Status word 63C3"), "{}", r.text);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 20 00 80 00" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(a.dialogs.is_empty());
    assert_eq!(transmits(&f), before + 2);
    // Another command still asks.
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 D6 00 00 01 FF" }),
    );
    approve(&mut a, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// In the window too, an agent's command the reader never answers ends at the call's time
/// limit, or when the agent cancels it: the window is free again, and serves the agent's next
/// calls, which say the reader is busy.
#[test]
fn an_agent_s_command_the_reader_never_answers_frees_the_window() {
    const READ: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x02];
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &[0x3B, 0x00]);
    f.hang_on(&READ);
    let mut a = connected(&f);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 B0 00 00 02", "timeout": 0.3 }),
    );
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains("passed its time limit (0.3 s)"),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("Test Reader 0 hasn't answered the command 00 B0 00 00 02"),
        "{}",
        r.text
    );
    assert!(
        a.agent_busy().is_none() && !a.worker.busy(),
        "the window is free"
    );
    let r = agent(&mut a, "readers", serde_json::json!({}));
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("busy: it hasn't answered"), "{}", r.text);
    let r = agent(&mut a, "exchanges", serde_json::json!({}));
    assert!(r.text.contains("The reader didn't answer in"), "{}", r.text);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(r.text.contains("The reader is still busy"), "{}", r.text);
    f.release();

    // The agent cancels a command that waits.
    let f = FakeSystem::with_card(READER, &ATR);
    f.hang_on(&READ);
    let mut a = connected(&f);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": "00 B0 00 00 02" }));
    let end = Instant::now() + Duration::from_secs(10);
    while a.agent_busy().is_none() {
        assert!(Instant::now() < end, "the call never started: {}", a.status);
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(100));
    a.agent_test_cancel();
    let r = agent_reply(&mut a, &rx);
    assert!(
        r.text.contains("The reader didn't answer in")
            && r.text
                .contains("ApduStudio stopped waiting, as it was asked to."),
        "the exchange: {}",
        r.text
    );
    assert!(
        r.text
            .contains("ApduStudio stopped waiting when the call was stopped"),
        "the agent's note: {}",
        r.text
    );
    assert!(a.agent_busy().is_none(), "the window is free");
    f.release();
}

const HANGS: [u8; 5] = [0x00, 0xB0, 0x00, 0x00, 0x02];

/// A card whose reader never answers READ BINARY until `release`, and answers GET CHALLENGE.
fn hanging_reader() -> FakeSystem {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.hang_on(&HANGS);
    f
}

/// The window's look at the reader, at once (its poll), once the reader thread is free.
fn look(a: &mut ApduStudio) {
    a.settle();
    a.last_presence_check = None;
    a.watch_reader();
    a.settle();
}

/// Looks at the reader until a note says `what`.
fn look_until(a: &mut ApduStudio, what: &str) -> String {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        look(a);
        let notes = a.transcript.notes(Level::Info);
        if let Some(n) = notes.iter().rev().find(|n| n.contains(what)) {
            return n.clone();
        }
        assert!(Instant::now() < end, "no note says {what:?}: {notes:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The window's note of a command its reader left unanswered: which, and what ends it.
fn stall_told(a: &ApduStudio, when: &str) {
    let m = messages(a);
    let told = m.iter().find(|m| {
        m.starts_with("Test Reader 0 hasn't answered the command 00 B0 00 00 02, sent ")
            && m.contains(&format!("ApduStudio stopped waiting {when}."))
            && m.contains("taking the card out, or unplugging the reader, ends it.")
            && m.contains("Until then, what needs Test Reader 0 says it is busy")
    });
    assert!(told.is_some(), "{m:?}\n{}", a.stall_timeline());
    assert_eq!(
        a.status,
        "Test Reader 0 hasn't answered the command 00 B0 00 00 02: take the card out, or \
         unplug the reader, to end it."
    );
}

/// Stops a JavaScript run on the hanging reader once its command is sent, `before` having run
/// as it starts, and waits for its end.
fn stop_at_once(f: &FakeSystem, before: impl FnOnce(&mut ApduStudio)) -> ApduStudio {
    let mut a = connected(f);
    let p = js_script(
        "hang-at-once",
        "import { reader } from \"apdustudio\";\n\
         export default function () { reader().send(\"00B0000002\"); }\n",
    );
    a.open_path(p.clone());
    a.start_js_run();
    a.settle();
    before(&mut a);
    let t = Instant::now();
    while !a.worker.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the command never went"
        );
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    let t = Instant::now();
    a.step_js(true);
    while a.running {
        assert!(t.elapsed() < Duration::from_secs(5), "the run never ended");
        a.pump();
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    look(&mut a);
    if let Some(d) = p.parent() {
        let _ = std::fs::remove_dir_all(d);
    }
    a
}

/// A stop's reason holds for the command it gave up, however late the reader thread gets to
/// it: a command the reader thread gets to after the stop doesn't go at all, and a look sent
/// before the command, answered after the stop, saw no stall yet. A JavaScript run gives its
/// wait up once, where a `.apdu` run gives it up again each frame until it ends.
#[test]
fn a_stop_s_reason_holds_for_the_command_it_gave_up_however_late_it_starts() {
    // The reader thread busy a moment: the command would start after the stop, and doesn't.
    let f = hanging_reader();
    let a = stop_at_once(&f, |a| {
        a.worker.call_quiet(
            |_| std::thread::sleep(Duration::from_millis(200)),
            |_: &mut ApduStudio, _| {},
        );
    });
    assert_eq!(f.begun(), 0, "nothing reached the reader: {:?}", f.sent());
    let m = messages(&a);
    assert!(!m.iter().any(|m| m.contains("hasn't answered")), "{m:?}");
    assert!(a.stalls.is_empty(), "no stall");

    // The look the run takes before its command, its answer applied after the stop: it ran
    // before the stall, and the next look tells it.
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let last = a.worker.next_number() + 1;
    a.gave_up = Some(("when the run was stopped", Instant::now(), last));
    a.tell_stalls(Vec::new(), Vec::new(), last - 1);
    let stall = reader::stall::Stall {
        reader: READER.into(),
        what: "the command 00 B0 00 00 02".into(),
        since: Instant::now(),
    };
    a.tell_stalls(vec![stall.clone()], Vec::new(), last + 1);
    stall_told(&a, "when the run was stopped");
    assert!(
        a.gave_up.is_none(),
        "a look after the jobs given up ends it"
    );
    // Once ended, a stall is an agent's.
    let later = reader::stall::Stall {
        since: Instant::now(),
        ..stall
    };
    a.tell_stalls(vec![later], Vec::new(), last + 2);
    assert!(
        messages(&a)
            .iter()
            .any(|m| m.contains("ApduStudio stopped waiting when the agent's call was stopped.")),
        "{:?}",
        messages(&a)
    );
}

/// Stop ends a run whose command the reader never answers half a second later: the window is
/// free, and says which reader hasn't answered which command and what ends it. What needs the
/// reader then says at once that it is busy, and the connection stays. The reader's answer at
/// last is told, and the connection works again.
#[test]
fn stop_gives_up_a_command_the_reader_never_answers() {
    let f = hanging_reader();
    let mut a = connected(&f);
    a.scenario = script("card: 00B0000002\ncard: 0084000008\n");
    a.start_run();
    a.settle();
    a.step_run(false);
    assert!(a.worker.busy(), "the command is on its way");
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    a.step_run(true);
    while a.running {
        assert!(t.elapsed() < Duration::from_secs(5), "the run never ended");
        a.pump();
        a.step_run(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    let n = last_note(&a);
    assert!(n.contains(runner::STOPPED_BY_USER), "{n}");
    assert!(n.contains("Result: 1 command, 0 passed, 1 failed"), "{n}");
    let (reply, _) = last_reply(&a).expect("the command shows");
    assert!(
        reply
            .as_ref()
            .is_err_and(|e| e.starts_with("The reader didn't answer in ")),
        "{reply:?}"
    );
    look(&mut a);
    stall_told(&a, "when the run was stopped");
    assert!(a.idle() && a.card_open, "{}", a.status);

    // What needs the reader says, at once, that it is busy; the connection stays.
    let t = Instant::now();
    a.command_text = "00 84 00 00 08".into();
    a.do_transmit();
    a.settle();
    let (reply, _) = last_reply(&a).expect("the command shows");
    assert!(
        reply
            .as_ref()
            .is_err_and(|e| e.starts_with("The reader is still busy")),
        "{reply:?}"
    );
    a.do_card_state();
    a.settle();
    assert_eq!(a.status, card::STALLED_TEXT);
    a.do_get_status();
    a.settle();
    assert!(
        last_reading(&a).contains("Busy It hasn't answered the command 00 B0 00 00 02, sent "),
        "{}",
        last_reading(&a)
    );
    a.start_run();
    a.settle();
    assert!(!a.running);
    assert!(
        a.status.starts_with(
            "Test Reader 0 is still busy: it hasn't answered the command 00 B0 00 00 02"
        ),
        "{}",
        a.status
    );
    a.do_disconnect(Disp::Leave);
    a.settle();
    assert!(a.card_open, "the connection stays");
    assert_eq!(a.status, card::STALLED_TEXT);
    look(&mut a);
    assert!(a.card_open && !a.card_removed, "{}", a.status);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(
        !f.sent().contains(&Sent::Transmit(CHALLENGE.to_vec())),
        "nothing went"
    );

    // The reader answers at last: told, and the connection works again.
    f.release();
    let n = look_until(&mut a, "answered at last");
    assert!(
        n.starts_with(
            "Test Reader 0 answered at last the command 00 B0 00 00 02, which ApduStudio had \
             stopped waiting for, "
        ) && n.contains("the status word")
            && n.ends_with("the reader is free again."),
        "{n}"
    );
    assert_eq!(a.status, "Test Reader 0 is free again.");
    a.do_transmit();
    a.settle();
    assert_eq!(
        last_reply(&a).map(|(r, _)| r),
        Some(Ok(vec![1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]))
    );
}

/// Esc gives up a command sent from the command line that the reader never answers; after a
/// second, the status says Esc does. Taking the card out ends the command: the window says
/// the card is gone, and the reader free.
#[test]
fn esc_gives_up_a_command_and_taking_the_card_out_ends_it() {
    let f = hanging_reader();
    let mut a = connected(&f);
    a.command_text = "00 B0 00 00 02".into();
    a.do_transmit();
    std::thread::sleep(SLOW + Duration::from_millis(50));
    frames_with_keys(&mut a, &[None]);
    assert_eq!(
        a.status,
        "Waiting for Test Reader 0 to answer: Esc stops waiting."
    );
    let t = Instant::now();
    frames_with_keys(&mut a, &[Some(egui::Key::Escape)]);
    while a.worker.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the command never ended"
        );
        frames_with_keys(&mut a, &[None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    let (reply, _) = last_reply(&a).expect("the command shows");
    assert!(
        reply
            .as_ref()
            .is_err_and(|e| e.starts_with("The reader didn't answer in ")),
        "{reply:?}"
    );
    look(&mut a);
    stall_told(&a, "when Esc was pressed");

    f.set_card(None);
    let n = look_until(&mut a, "answered at last");
    assert!(n.contains("SCARD_F_INTERNAL_ERROR"), "{n}");
    assert!(
        a.transcript
            .notes(Level::Info)
            .iter()
            .any(|n| n == "Card removed from Test Reader 0"),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    assert!(a.card_removed, "{}", a.status);
}

/// The person's Esc on a command the reader still answers in time leaves no stall. An agent's
/// call that stalls before the window looks at the reader again is the agent's: told as its
/// call's, and its late answer left to the agent; the window says only that the reader is free.
#[test]
fn an_agent_s_stall_after_the_person_s_esc_is_the_agent_s() {
    let f = hanging_reader();
    f.state.lock().unwrap().delay = Duration::from_millis(200);
    let mut a = connected(&f);
    a.command_text = "00 84 00 00 08".into();
    a.do_transmit();
    on_its_way(&f, 1);
    a.give_up_waiting("when Esc was pressed");
    a.settle();
    assert_eq!(
        last_reply(&a).map(|(r, _)| r),
        Some(Ok(vec![1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00])),
        "answered within the grace"
    );
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 B0 00 00 02", "timeout": 0.3 }),
    );
    assert!(r.text.contains("The reader didn't answer in"), "{}", r.text);
    look(&mut a);
    stall_told(&a, "when the agent's call was stopped");

    f.release();
    let n = look_until(&mut a, "answered at last");
    assert!(
        n.ends_with("which ApduStudio had stopped waiting for: the reader is free again."),
        "{n}"
    );
    let r = agent(&mut a, "readers", serde_json::json!({}));
    assert!(
        r.text
            .contains("Test Reader 0 answered at last the command 00 B0 00 00 02")
            && r.text.contains("the status word"),
        "the agent is told: {}",
        r.text
    );
}

/// Stop ends a JavaScript run, and Esc the console's entry, whose command the reader never
/// answers.
#[test]
fn stop_gives_up_a_javascript_command_the_reader_never_answers() {
    let f = hanging_reader();
    let mut a = connected(&f);
    let p = js_script(
        "hang",
        "import { reader } from \"apdustudio\";\n\
         export default function () { reader().send(\"00B0000002\"); }\n",
    );
    a.open_path(p.clone());
    a.start_js_run();
    a.settle();
    let t = Instant::now();
    while !a.worker.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the command never went"
        );
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    a.step_js(true);
    while a.running {
        assert!(t.elapsed() < Duration::from_secs(5), "the run never ended");
        a.pump();
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    look(&mut a);
    stall_told(&a, "when the run was stopped");
    f.release();
    look_until(&mut a, "answered at last");
    if let Some(d) = p.parent() {
        let _ = std::fs::remove_dir_all(d);
    }

    // The console's entry, stopped once its command is on its way: timed from Esc, not from
    // the entry's start, which counts the frames of a loaded machine.
    let f = hanging_reader();
    let mut a = connected(&f);
    a.console.text = "reader().send('00B0000002')".into();
    a.eval_console();
    let t = Instant::now();
    while !a.worker.busy() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the command never went"
        );
        a.pump();
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    a.step_js(true);
    while a.running {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the entry never ended"
        );
        a.pump();
        a.step_js(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    look(&mut a);
    stall_told(&a, "when the console's entry was stopped");
    f.release();
}

#[test]
fn the_agent_s_connection_is_the_window_s() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &[0x3B, 0x00]);
    let mut a = app_with(&f);
    assert!(!a.card_open);
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": "Other" }));
    assert!(!r.error, "{}", r.text);
    assert!(a.card_open);
    assert_eq!(a.reader_name(), "Other Reader 1");
    assert_eq!(a.card_info.as_ref().unwrap().atr, vec![0x3B, 0x00]);
    assert!(
        last_note(&a).starts_with("Test Agent: Connected to Other Reader 1 (Shared, protocol T1)"),
        "{}",
        last_note(&a)
    );

    let r = agent(
        &mut a,
        "disconnect",
        serde_json::json!({ "disposition": "reset" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(!a.card_open);
    assert_eq!(f.sent().last(), Some(&Sent::Disconnect(Disp::Reset)));
}

/// Waits until the agent's call asks the person's approval.
fn approval_asked(a: &mut ApduStudio) {
    let end = Instant::now() + Duration::from_secs(10);
    while !a.dialogs.front().is_some_and(|d| d.is_agent()) {
        assert!(Instant::now() < end, "no approval asked: {}", a.status);
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn an_approval_the_agent_cancels_says_who_and_sends_nothing() {
    // Codex gives up a call after its time limit, and says so (notifications/cancelled).
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    approval_asked(&mut a);
    a.agent_test_cancel();
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(
        r.text
            .contains("the agent cancelled the call before the person answered"),
        "{}",
        r.text
    );
    assert!(!a.dialogs.iter().any(|d| d.is_agent()), "the approval went");
    assert_eq!(transmits(&f), 0, "nothing went to the card");
    assert_eq!(a.status, "Test Agent cancelled its send.");
    let m = messages(&a);
    assert!(
        !m.iter().any(|m| m.contains("ApduStudio's window")),
        "the person didn't stop it: {m:?}"
    );
}

#[test]
fn an_approval_the_person_stops_says_who() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    approval_asked(&mut a);
    a.stop_agent();
    let r = agent_reply(&mut a, &rx);
    assert!(
        r.error
            && r.text
                .contains("the person stopped the call in ApduStudio's window before answering"),
        "{}",
        r.text
    );
    assert_eq!(transmits(&f), 0);
    assert_eq!(a.status, "Test Agent's send stopped.");
}

/// The person's time to read an approval doesn't count in the call's time limit, which is the
/// card's: the approval stays while they read, and the command goes once they approve. (`send`
/// asks before its clock starts; `eval` and `run` ask on the way.)
#[test]
fn an_approval_stops_the_clock_of_the_call_s_time_limit() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "eval",
        serde_json::json!({
            "code": "reader().send('00 20 00 80 08 31 32 33 34 35 36 37 38').sw",
            "timeout": 0.5
        }),
    );
    approval_asked(&mut a);
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rx.try_recv().is_err(), "the call goes on");
    assert!(
        a.dialogs.front().is_some_and(|d| d.is_agent()),
        "the approval still shows"
    );
    approve(&mut a, true, false);
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(!r.text.contains("time limit"), "{}", r.text);
    assert_eq!(transmits(&f), 1, "the command went");
}

/// An approval the person doesn't answer goes after `APPROVAL_WAIT`: nothing is sent, the agent
/// reads why and what to do, and the exchanges say it.
#[test]
fn an_approval_nobody_answers_goes_after_ten_minutes_and_sends_nothing() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    approval_asked(&mut a);
    a.agent_test_age_approvals(super::agent::APPROVAL_WAIT - Duration::from_secs(5));
    a.serve_agents();
    assert!(a.dialogs.front().is_some_and(|d| d.is_agent()), "not yet");
    a.agent_test_age_approvals(Duration::from_secs(5));
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(
        r.text.contains(
            "ApduStudio didn't send 00 20 00 80 08 31 32 33 34 35 36 37 38, VERIFY (00 20): the \
             person didn't answer its approval in ApduStudio's window in 10 minutes. Call again \
             once they are there to approve it."
        ),
        "{}",
        r.text
    );
    assert!(!a.dialogs.iter().any(|d| d.is_agent()), "the approval went");
    assert_eq!(transmits(&f), 0, "nothing went to the card");
    let warnings = a.transcript.notes(Level::Warning);
    assert!(
        warnings.iter().any(|w| w.starts_with(
            "Withdrawn after 10 minutes without an answer, for Test Agent: 00 20 00 80 08"
        ) && w.ends_with("Nothing was sent.")),
        "{warnings:?}"
    );
}

/// Whatever happens, a command of a call already stopped doesn't go: one the person approves
/// after the call ended, say.
#[test]
fn a_command_approved_after_its_call_stopped_does_not_go() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    let ap = asked_approval(&mut a);
    a.agent_test_time_out();
    a.agent_answered(ap, true, false);
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(r.text.contains("Not sent"), "{}", r.text);
    assert_eq!(transmits(&f), 0, "nothing went to the card");
}

/// An approval of a call already stopped goes at once: its time limit came as it was asked,
/// before the approval stopped its clock. Nothing is sent, and the agent reads why.
#[test]
fn an_approval_of_a_call_already_stopped_goes_at_once() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": "00 20 00 80 08 31 32 33 34 35 36 37 38" }),
    );
    approval_asked(&mut a);
    a.agent_test_time_out();
    a.serve_agents();
    assert!(!a.dialogs.iter().any(|d| d.is_agent()), "the approval went");
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(
        r.text
            .contains("the call passed its time limit before the person answered"),
        "{}",
        r.text
    );
    assert_eq!(transmits(&f), 0, "nothing went to the card");
}

#[test]
fn esc_stops_the_agent_s_call() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call("eval", serde_json::json!({ "code": "for (;;) {}" }));
    let end = Instant::now() + Duration::from_secs(10);
    while a.agent_busy().is_none() {
        assert!(Instant::now() < end);
        a.serve_agents();
    }
    // At once: the console's engine may still be starting, and the stop waits for the entry.
    a.stop_agent();
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(a.status.contains("stopped"), "{}", a.status);
    // The console goes on.
    let r = agent(&mut a, "eval", serde_json::json!({ "code": "1 + 1" }));
    assert_eq!(r.data.as_ref().unwrap()["value"], "2", "{}", r.text);
}

#[test]
fn apdustudio_cli_mcp_attaches_to_the_window_through_the_channel() {
    use crate::mcp::{Cancel, Tools};
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut a = connected(&f);
    let name = format!("ApduStudio-mcp-test-{}", std::process::id());
    a.listen_for_agents(&name, None);
    assert_eq!(a.agent.channel, Some(Ok(name.clone())));

    let serve = |a: &mut ApduStudio, t: &std::thread::JoinHandle<_>| {
        let end = Instant::now() + Duration::from_secs(10);
        while !t.is_finished() {
            assert!(Instant::now() < end, "the call never ended: {}", a.status);
            a.pump();
            a.serve_agents();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let n = name.clone();
    let t = std::thread::spawn(move || {
        let mut cli = crate::cli::mcp::Attaching::for_test(&n);
        cli.client("Claude Code");
        let args = serde_json::json!({ "command": "00 84 00 00 08" });
        let r = cli.call("send", args.as_object().unwrap(), &Cancel::default());
        // A call that the agent cancels, through a channel's connection of its own.
        let cancel = Cancel::default();
        let c = cancel.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            c.cancel();
        });
        let args = serde_json::json!({ "code": "for (;;) {}" });
        let stopped = cli.call("eval", args.as_object().unwrap(), &cancel);
        stopper.join().unwrap();
        (r, stopped)
    });
    serve(&mut a, &t);
    let (r, stopped) = t.join().unwrap();
    assert!(!r.error, "{}", r.text);
    assert!(
        r.text.starts_with("(ApduStudio's window is open"),
        "{}",
        r.text
    );
    assert!(
        r.text.contains("< 01 02 03 04 05 06 07 08 90 00"),
        "{}",
        r.text
    );
    // Through the window, the structured part comes whole, the note in front.
    let d = r.data.as_ref().expect("a structured part");
    assert_eq!(d["response"], "01 02 03 04 05 06 07 08 90 00");
    assert!(
        d["notes"][0]
            .as_str()
            .is_some_and(|n| n.starts_with("(ApduStudio's window is open")),
        "{d}"
    );
    assert_eq!(a.agent.client.as_deref(), Some("Claude Code"));
    assert!(a
        .transcript
        .notes(Level::Info)
        .contains(&"Claude Code: send 00 84 00 00 08".to_string()));
    assert!(stopped.error, "{}", stopped.text);
    assert!(a.agent_busy().is_none());
}

/// `apdustudio-cli mcp` attaches to the window that listens: one on the simulated readers
/// leaves the person's agents to the card.
#[test]
fn a_demo_window_does_not_serve_agents() {
    let f = FakeSystem::with_card(READER, &ATR);
    assert!(ApduStudio::create(opts(), f.opener()).serves_agents());
    let demo = Options {
        demo: true,
        ..opts()
    };
    assert!(!ApduStudio::create(demo, f.opener()).serves_agents());
    // Nor one that takes a screenshot and closes.
    let shot = Options {
        screenshot: Some("shot.png".into()),
        ..opts()
    };
    assert!(!ApduStudio::create(shot, f.opener()).serves_agents());
}

/// The window's agent sends as the window does (its Follow box), and numbers its exchanges as
/// the exchanges tool lists them.
#[test]
fn the_window_s_agent_follows_the_window_s_settings() {
    let f = FakeSystem::with_card(READER, &ATR);
    let get_data = [0x80, 0xCA, 0xDF, 0x20, 0x00];
    f.answer(&get_data, &[0x61, 0x05]);
    f.answer(
        &[0x00, 0xC0, 0x00, 0x00, 0x05],
        &[0xDF, 0x20, 0x02, 0x00, 0x2A, 0x90, 0x00],
    );
    let mut a = connected(&f);
    a.transcript.note(Level::Info, "a note takes a number too");
    for follow in [false, true] {
        a.settings.follow_up = follow;
        // Allowed for the session: GET DATA of class 80 isn't a reading command.
        let rx = a.agent_test_call("send", serde_json::json!({ "command": "80 CA DF 20 00" }));
        approve(&mut a, true, false);
        let r = agent_reply(&mut a, &rx);
        assert!(!r.error, "{}", r.text);
        let data = r.data.expect("data");
        let want = if follow {
            "DF 20 02 00 2A 90 00"
        } else {
            "61 05"
        };
        assert_eq!(data["response"], want, "follow {follow}");
        let n = data["number"].as_u64().expect("a number");
        let listed = agent(&mut a, "exchanges", serde_json::json!({ "from": n }));
        let first = &listed.data.expect("data")["exchanges"][0];
        assert_eq!(first["number"], n, "{}", listed.text);
        assert_eq!(first["command"], "80 CA DF 20 00");
    }
}

/// The program that sent a call ends while the person is asked: the approval goes, nothing is
/// sent.
#[test]
fn an_approval_goes_when_the_agent_s_program_ends() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let name = format!("ApduStudio-mcp-gone-{}", std::process::id());
    a.listen_for_agents(&name, None);
    let mut cli = crate::mcp::channel::connect(&name).expect("connects");
    cli.send(&serde_json::json!({ "call": {
        "id": "1-1",
        "tool": "send",
        "client": "Claude Code",
        "arguments": { "command": "00 D6 00 00 01 00" },
    } }))
    .unwrap();
    approval_asked(&mut a);
    drop(cli);
    let end = Instant::now() + Duration::from_secs(10);
    while a.dialogs.front().is_some_and(|d| d.is_agent()) || a.agent_busy().is_some() {
        assert!(Instant::now() < end, "the approval stays: {}", a.status);
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(transmits(&f), 0, "nothing is sent");
    assert!(
        messages(&a)
            .contains(&"Claude Code ended before its send did: the call stops.".to_string()),
        "{:?}",
        messages(&a)
    );
}

/// A script's approval says how many commands, of which kinds, and lists each, its name first:
/// at the default size, all 15 in view, the VERIFY at the end too; the reader's name is never
/// cut across lines.
#[test]
fn an_approval_shows_every_command_of_a_script_and_its_iterations() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let dir = std::env::temp_dir().join(format!("apdustudio-approve-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("many.apdu");
    let mut body = String::from("apdustudio-script 1\n");
    for i in 0..14 {
        body.push_str(&format!("card: 00 D6 00 {i:02X} 01 00\n"));
    }
    // Made up: the PIN 1234, and 20 bytes of data to see a long command shortened.
    body.push_str("card: 00 20 00 80 04 31 32 33 34\n");
    body.push_str(&format!("card: 00 D6 00 20 14 {}\n", ["AA"; 20].join(" ")));
    std::fs::write(&path, body).unwrap();
    let _rx = a.agent_test_call(
        "run",
        serde_json::json!({ "script": path.to_string_lossy(), "iterations": 2 }),
    );
    approval_asked(&mut a);
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.front() else {
        unreachable!()
    };
    assert_eq!((ap.commands.len(), ap.times), (16, 2));
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let update = crate::mcp::guard::name(Target::Card, &[0x00, 0xD6, 0x00, 0x00, 0x01, 0x00]);
    let verify = crate::mcp::guard::name(Target::Card, &[0x00, 0x20, 0x00, 0x80]);
    for said in [
        format!("It wants to run {}, 2 times over", path.display()),
        format!("on the card in {}.", READER.replace(' ', "\u{a0}")),
        format!(
            "It sends these 16 commands, which don't only read: {}, {}.",
            format!("15 {update}").replace(' ', "\u{a0}"),
            format!("1 {verify}").replace(' ', "\u{a0}")
        ),
    ] {
        assert_eq!(d.find(&said).len(), 1, "{said}");
    }
    assert_eq!(d.find(&verify).len(), 1, "the VERIFY is listed");
    assert_eq!(d.find(&update).len(), 15);
    // A long command whole, 16 bytes to a line: nothing shows on hover only.
    let rest = ["AA"; 9].join(" ");
    let whole = format!("00 D6 00 20 14 AA AA AA AA AA AA AA AA AA AA AA\n{rest}");
    assert_eq!(d.find(&whole).len(), 1, "{whole}");
    // All of them in view at the default size; the last ones scroll at the smallest.
    for dark in [false, true] {
        let drawn = draw_at(&mut a, dark, 3, WINDOW_SIZE);
        assert!(drawn.contains("00 20 00 80 04 31 32 33 34\n"), "{drawn}");
        assert!(drawn.contains(&format!("{rest}\n")), "{drawn}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The approval of a command a library declares as reading offers to trust the declaration;
/// the settings keep what the person trusts.
#[test]
fn an_approval_offers_to_trust_what_a_library_declares() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let libs = std::env::temp_dir().join(format!("apdustudio-trust-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&libs);
    std::fs::create_dir_all(&libs).unwrap();
    std::fs::write(
        libs.join(crate::mcp::guard::FILE_NAME),
        r#"{ "reading": [ { "command": "84 B2", "name": "READ RECORD (class 84)" } ] }"#,
    )
    .unwrap();
    a.settings.libraries = vec![libs.clone()];
    let rx = a.agent_test_call("send", serde_json::json!({ "command": "84 B2 01 04 10" }));
    approval_asked(&mut a);
    let Some(dialogs::Dialog::Agent(mut ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    assert_eq!(ap.declared.len(), 1);
    assert_eq!(ap.declared[0].text(), "84 B2");
    ap.trust = true;
    a.agent_answered(ap, true, false);
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert_eq!(a.settings.trusted_reading, vec!["84 B2".to_string()]);
    let notes = a.transcript.notes(Level::Info);
    assert!(
        notes.iter().any(|n| n.contains("Trusted as reading")),
        "{notes:?}"
    );
    let _ = std::fs::remove_dir_all(&libs);
}

// ------------------------------------------------------------ the card's errors

/// A card taken out after the connection: a command and Card state fail with PC/SC's error and
/// say to connect again; a run doesn't start, and says to put a card in. Runs used to go on,
/// each command failing: with a phone, 435 failed so.
#[test]
fn a_card_taken_out_fails_commands_and_says_to_connect_again() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    f.set_card(None);
    a.command_text = "00 A4 00 00 02 7F 10".into();
    a.do_transmit();
    a.settle();
    let removed = "The card was taken out (SCARD_W_REMOVED_CARD, 0x80100069)";
    assert_eq!(a.status, removed);
    assert_eq!(
        last_reply(&a),
        Some((Err(removed.into()), Verdict::Unchecked))
    );
    let again = "The card was removed or reset since the connection: put it back if it was taken out, then Reconnect.";
    assert_eq!(messages(&a), [again]);
    a.do_card_state();
    a.settle();
    assert_eq!(a.status, removed);
    assert_eq!(messages(&a), [again, again]);

    a.scenario = script("step: a\ncard: 00A40000027F10\nstep: b\ncard: 00A40000027F10\n");
    run_to_end(&mut a);
    assert_eq!(
        a.status,
        format!(
            "No card in {READER}: the connection's card is gone, and the run didn't start. Put \
             a card in, then Run again."
        )
    );
    assert!(a.run.is_none() && a.card_removed);
    assert_eq!(transmits(&f), 0, "nothing reached a card");

    // Connected again to the card put back, it answers.
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    a.do_reconnect();
    a.settle();
    a.do_transmit();
    a.settle();
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
}

/// A card reset by another program, once: the command fails with PC/SC's error and says to
/// connect again; the next goes.
#[test]
fn a_card_reset_by_another_program_says_to_connect_again() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    f.fail_next(reader::fake::Op::Transmit, reader::Error::ResetCard);
    let mut a = connected(&f);
    a.command_text = "00 A4 00 00 02 7F 10".into();
    a.do_transmit();
    a.settle();
    assert!(a.status.contains("SCARD_W_RESET_CARD"), "{}", a.status);
    assert_eq!(
        messages(&a),
        ["The card was removed or reset since the connection: put it back if it was taken out, then Reconnect."]
    );
    a.do_transmit();
    a.settle();
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
}

/// Unplugging the connected reader then Refresh: its connection is closed, not given to the
/// reader that takes its place in the list.
#[test]
fn a_reader_unplugged_takes_its_connection_with_it() {
    let f = many_readers(2);
    let mut a = app_with(&f);
    a.choose_reader(1);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open);
    f.state.lock().unwrap().readers.remove(1);
    a.refresh_readers();
    a.settle();
    assert!(!a.card_open, "the connection went with its reader");
    assert!(a.card_info.is_none());
    assert_eq!(a.reader, Some(0));
    assert!(
        messages(&a)
            .iter()
            .any(|m| m == "Test Reader 1 is no longer listed: its connection is closed."),
        "{:?}",
        messages(&a)
    );
    assert!(f.sent().contains(&Sent::Disconnect(Disp::Leave)));

    // Waiting for a card in a reader that goes: the wait stops.
    let f = many_readers(2);
    f.state.lock().unwrap().readers[1].card = None;
    let mut a = app_with(&f);
    a.choose_reader(1);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.waiting.is_some(), "{}", a.status);
    f.state.lock().unwrap().readers.remove(1);
    a.refresh_readers();
    a.settle();
    assert!(a.waiting.is_none());
    assert!(!a.card_open);
}

/// Reconnect while the card is still out: the window doesn't show a connection and a wait at
/// once.
#[test]
fn reconnect_without_the_card_neither_connects_nor_waits() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    f.set_card(None);
    a.card_removed = true;
    a.do_reconnect();
    a.settle();
    assert!(a.waiting.is_none(), "{}", a.status);
    assert!(a.status.contains("isn't back"), "{}", a.status);
}

/// Up while a row's answer is on its way: the row stays where its answer goes.
#[test]
fn rows_stay_in_place_while_an_answer_is_on_its_way() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.scenario = script("card: 00A40000027F10\ncard: 0084000008\ncard: 00B2000008\n");
    f.state.lock().unwrap().delay = Duration::from_millis(300);
    a.set_index(1);
    a.step_selected();
    assert!(a.worker.busy());
    a.move_row(true);
    a.delete_row();
    a.add_row();
    assert_eq!(a.scenario.commands.len(), 3);
    assert_eq!(a.scenario.commands[1].text, "0084000008", "not moved");
    assert!(a.status.contains("Wait for the answer"), "{}", a.status);
    a.settle();
    a.set_index(2);
    a.move_row(true);
    assert_eq!(
        a.scenario.commands[1].text, "00B2000008",
        "moved once the answer is in"
    );
}

/// Unplugged while the window waits for a card in it: the next look ends the wait, without a
/// Refresh, so the agent's calls don't wait for ever.
#[test]
fn a_reader_unplugged_ends_the_wait_for_a_card() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.set_card(None);
    let mut a = app_with(&f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.waiting.is_some(), "{}", a.status);
    f.state.lock().unwrap().readers.clear();
    a.last_presence_check = None;
    a.wait_for_card();
    a.settle();
    assert!(a.waiting.is_none(), "{}", a.status);
    assert!(a.status.contains("no longer there"), "{}", a.status);
}

/// A `.apdu` run goes at the card's pace, not a command a frame: a frame runs as many as fit in
/// its share.
#[test]
fn an_apdu_run_sends_many_commands_a_frame() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.opts.run_share = Duration::from_millis(8);
    a.scenario = script(&"card: 00A40000027F10\nexpect: 9000\n".repeat(60));
    let before = transmits(&f);
    a.start_run();
    a.settle();
    let mut frames = 0;
    while a.running && frames < 1000 {
        a.pump();
        a.step_run(false);
        frames += 1;
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!a.running, "the run never finished");
    assert_eq!(transmits(&f) - before, 60);
    assert!(
        a.status.starts_with("Run finished: 60 passed"),
        "{}",
        a.status
    );
    // A command a frame took 60 frames and more; the bound leaves room for a loaded machine.
    assert!(frames < 30, "{frames} frames for 60 commands");
}

/// The command line's history, the CCID escape field's and the chosen reader are there again in
/// the next session.
#[test]
fn the_next_session_starts_from_the_last_one() {
    let dir = std::env::temp_dir().join(format!("apdu-studio-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let f = many_readers(2);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut o = opts();
    o.settings = Some(path.clone());
    let mut a = ApduStudio::create(o, f.opener());
    a.settle();
    a.choose_reader(1);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    a.command_text = "00 A4 00 00 02 7F 10".into();
    a.send_command_line();
    a.settle();
    a.escape_text = "01 02".into();
    a.do_escape();
    a.settle();
    a.begin_quit();
    let kept = std::fs::read_to_string(&path).expect("kept");
    assert!(
        kept.contains("history = ['00 A4 00 00 02 7F 10']"),
        "{kept}"
    );
    assert!(kept.contains("escape_history = ['01 02']"), "{kept}");
    assert!(kept.contains("last_reader = 'Test Reader 1'"), "{kept}");

    let mut o = opts();
    o.settings = Some(path);
    let mut b = ApduStudio::create(o, f.opener());
    b.settle();
    assert_eq!(b.history, vec!["00 A4 00 00 02 7F 10".to_string()]);
    assert_eq!(b.escape_history, vec!["01 02".to_string()]);
    assert_eq!(b.reader_name(), "Test Reader 1");
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Save...** writes the exchanges shown, as text or as JSON lines; **Add to script** turns an
/// exchange into a row that expects its answer's length and status word.
#[test]
fn exchanges_are_saved_and_added_to_the_script() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut a = connected(&f);
    a.command_text = "0084000008".into();
    a.send_command_line();
    a.settle();
    let dir = std::env::temp_dir().join(format!("apdu-studio-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let txt = dir.join("x.txt");
    a.save_exchanges_to(&txt);
    let t = std::fs::read_to_string(&txt).unwrap();
    assert!(t.contains("00 84 00 00 08"), "{t}");
    let jsonl = dir.join("x.jsonl");
    a.save_exchanges_to(&jsonl);
    let j = std::fs::read_to_string(&jsonl).unwrap();
    let lines: Vec<serde_json::Value> = j
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "{j}");
    assert_eq!(lines[0]["command"], "00 84 00 00 08");
    assert_eq!(lines[0]["source"], "window");
    let _ = std::fs::remove_dir_all(&dir);

    let e = a
        .transcript
        .entries()
        .rev()
        .find(|e| matches!(e.body, Body::Exchange { .. }))
        .cloned()
        .unwrap();
    a.add_to_script(&e);
    let c = &a.scenario.commands[0];
    assert_eq!(c.text, "00 84 00 00 08");
    assert_eq!(c.expected.as_deref(), Some("?? ?? ?? ?? ?? ?? ?? ?? 90 00"));
    assert!(a.scenario_modified);
}

/// Opening or saving puts a script first in the Recent list, which the next session keeps;
/// a recent script asks about unsaved changes as Open does, and one gone leaves the list.
#[test]
fn recent_scripts_are_kept_and_opened_again() {
    let dir = std::env::temp_dir().join(format!("apdu-studio-recent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let one = dir.join("one.apdu");
    let two = dir.join("two.apdu");
    std::fs::write(&one, "apdustudio-script 1\ncard: 00 A4 00 00 02 3F 00\n").unwrap();
    std::fs::write(&two, "apdustudio-script 1\ncard: 00 84 00 00 08\n").unwrap();
    let settings = dir.join("ApduStudio.toml");
    let f = FakeSystem::with_card(READER, &ATR);
    let mut o = opts();
    o.settings = Some(settings.clone());
    let mut a = ApduStudio::create(o, f.opener());
    a.open_path(one.clone());
    a.open_path(two.clone());
    assert_eq!(
        a.settings.recent,
        vec![two.clone(), one.clone()],
        "{}",
        a.status
    );

    // Unsaved changes: the question first, then the script.
    a.scenario_modified = true;
    a.open_recent(one.clone());
    let d = a.dialogs.pop_front().expect("the question");
    assert_eq!(a.file.as_ref(), Some(&two));
    a.answered(d, true, false);
    assert_eq!(a.file.as_ref(), Some(&one));
    assert_eq!(a.settings.recent, vec![one.clone(), two.clone()]);

    // Gone: said, and left out.
    std::fs::remove_file(&two).unwrap();
    a.open_recent(two.clone());
    assert_eq!(a.settings.recent, vec![one.clone()]);
    assert!(a.status.contains("isn't there any more"), "{}", a.status);

    a.begin_quit();
    let (kept, _) = settings::load(&settings);
    assert_eq!(kept.recent, vec![one]);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------- phones

/// The demo's readers, the simulated phone last, in the window.
fn with_demo_phone() -> ApduStudio {
    let phones = crate::reader::phone::Phones::default();
    let mut a = ApduStudio::create_with(opts(), crate::demo::opener(&phones), phones);
    a.settle();
    a
}

/// Connects to the demo's phone.
fn on_the_phone() -> ApduStudio {
    let mut a = with_demo_phone();
    a.choose_reader(2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    a
}

/// Phone link §9.5: each command a phone takes carries who sent it and the number the window
/// lists its exchange by, which the agent is told too; GET RESPONSE shares its command's.
#[test]
fn a_phone_shows_each_command_with_the_number_the_window_lists_its_exchange_by() {
    use crate::reader::Origin;
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    const SELECT: &str = "00 A4 04 00 06 F0 41 50 44 55 01 00";
    // The person's SELECT and GET UID; GET DATA, answered 61 05, and its GET RESPONSE.
    a.command_text = SELECT.into();
    a.do_transmit();
    a.settle();
    a.do_get_uid();
    a.settle();
    a.settings.follow_up = true;
    a.command_text = "80 CA DF 20 00".into();
    a.do_transmit();
    a.settle();
    // An agent's reading command.
    let r = agent(&mut a, "send", serde_json::json!({ "command": SELECT }));
    assert!(!r.error, "{}", r.text);
    let listed: Vec<u64> = a
        .exchange_entries(|_| true)
        .iter()
        .map(|e| e.number)
        .collect();
    assert_eq!(
        listed.len(),
        5,
        "SELECT, GET UID, GET DATA, GET RESPONSE, SELECT"
    );
    let heard: Vec<_> = sim.heard().iter().map(|w| (w.by, w.exchange)).collect();
    let person = |n: u64| (Some(Origin::Person), Some(n));
    assert_eq!(
        heard,
        [
            person(listed[0]),
            person(listed[1]),
            person(listed[2]),
            person(listed[2]),
            (Some(Origin::Agent), Some(listed[4])),
        ]
    );
    assert_eq!(
        r.data.and_then(|d| d["number"].as_u64()),
        Some(listed[4]),
        "the number the agent was told"
    );
    // The person sees each number under the clock, the phone's for the command; the GET
    // RESPONSE listed apart, its own; the Copy and Save text too.
    let text = a.transcript.to_text();
    let shown: Vec<u64> = text
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix('#'))
        .filter_map(|l| l.split_once("  < "))
        .filter_map(|(n, _)| n.parse().ok())
        .collect();
    assert_eq!(shown, listed, "{text}");
}

/// Phone link §6: through a phone, the time the window lists is the phone's measure of the card's
/// exchange (3 ms here), not the PC's clock, which the way to the phone fills (40 ms and more);
/// the exchange keeps the round trip apart for its detail. So for the person's command, GET UID
/// (which the phone answers alone: 0), each command of a 61xx suite, and an agent's command;
/// the `exchanges` tool gives both.
#[test]
fn a_phone_s_exchanges_take_the_phone_s_measure_and_keep_the_round_trip() {
    const CARD: Duration = Duration::from_millis(3);
    const WAY: Duration = Duration::from_millis(40);
    let phones = crate::reader::phone::Phones::default();
    let mut sim = crate::demo::phone();
    sim.delay = WAY;
    sim.measure = Some(CARD);
    phones.add_simulated(crate::demo::PHONE, std::sync::Arc::new(sim));
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    const SELECT: &str = "00 A4 04 00 06 F0 41 50 44 55 01 00";
    a.command_text = SELECT.into();
    a.do_transmit();
    a.settle();
    a.do_get_uid();
    a.settle();
    a.settings.follow_up = true;
    a.command_text = "80 CA DF 20 00".into();
    a.do_transmit();
    a.settle();
    let r = agent(&mut a, "send", serde_json::json!({ "command": SELECT }));
    assert!(!r.error, "{}", r.text);
    let times: Vec<(Option<Duration>, Option<Duration>)> = a
        .transcript
        .entries()
        .filter_map(|e| match &e.body {
            Body::Exchange {
                took, round_trip, ..
            } => Some((*took, *round_trip)),
            _ => None,
        })
        .collect();
    let card: Vec<_> = times.iter().map(|(t, _)| *t).collect();
    let z = Duration::ZERO;
    assert_eq!(
        card,
        [Some(CARD), Some(z), Some(CARD), Some(CARD), Some(CARD)],
        "SELECT, GET UID, GET DATA, GET RESPONSE, the agent's SELECT"
    );
    for (_, all) in &times {
        assert!(all.is_some_and(|d| d >= WAY), "{times:?}");
    }
    let text = a.transcript.to_text();
    assert!(text.contains("44 4D 90 00  3 ms\n"), "{text}");
    let list = a.exchange_entries(|_| true);
    for e in &list {
        let all = e.record.round_trip_ms.expect("the round trip");
        assert!(all >= 40.0, "{e:?}");
    }
    let ms: Vec<_> = list.iter().map(|e| e.record.ms).collect();
    assert_eq!(ms, [Some(3.0), Some(0.0), Some(3.0), Some(3.0), Some(3.0)]);
}

#[test]
fn the_demo_s_phone_is_a_reader_after_the_others_and_its_card_answers() {
    let a = with_demo_phone();
    assert_eq!(
        a.readers,
        [
            crate::demo::READER,
            crate::demo::SAM_READER,
            crate::demo::PHONE_READER,
            crate::demo::TAG_READER
        ]
    );
    let mut a = {
        drop(a);
        on_the_phone()
    };
    // PC/SC part 3's ATR for a contactless card, its historical bytes "APDU".
    assert_eq!(
        a.card_info.as_ref().map(|c| c.atr.clone()),
        Some(vec![0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05])
    );
    // The phone answers PC/SC's GET DATA itself.
    a.do_get_uid();
    a.settle();
    assert_eq!(
        last_reply(&a).map(|(r, _)| r),
        Some(Ok(vec![0x08, 0xA1, 0x23, 0x45, 0x90, 0x00]))
    );
    // The card answers as the demo card does.
    a.command_text = "00 A4 04 00 06 F0 41 50 44 55 01".into();
    a.do_transmit();
    a.settle();
    let Some((Ok(fci), _)) = last_reply(&a) else {
        panic!("no answer: {}", a.status)
    };
    assert_eq!(fci[..2], [0x6F, 0x0E]);
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
}

/// The demo's second phone holds a storage card: present with the ATR PC/SC part 3 builds for
/// it, its blocks read and written by READ BINARY and UPDATE BINARY, a frame carried by a
/// transparent exchange, its answer decoded object by object; a command of another class gets
/// 68 00 from the phone; Card info tells the card's facts.
#[test]
fn the_demo_s_storage_card_takes_pc_sc_s_class_ff_commands() {
    let mut a = with_demo_phone();
    a.choose_reader(3);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    assert_eq!(
        a.card_info.as_ref().map(|c| c.atr.clone()),
        Some(vec![
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x0B, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x63
        ])
    );
    let send = |a: &mut ApduStudio, hex: &str| {
        a.command_text = hex.into();
        a.do_transmit();
        a.settle();
        match last_reply(a) {
            Some((Ok(r), _)) => r,
            other => panic!("{hex}: {other:?}, {}", a.status),
        }
    };
    assert_eq!(send(&mut a, "FF B0 00 00 04"), b"APDU\x90\x00");
    assert_eq!(send(&mut a, "FF D6 00 02 04 A1 23 45 67"), [0x90, 0x00]);
    assert_eq!(
        send(&mut a, "FF B0 00 02 04"),
        [0xA1, 0x23, 0x45, 0x67, 0x90, 0x00]
    );
    assert_eq!(send(&mut a, "00 B0 00 00 04"), [0x68, 0x00]);
    assert_eq!(send(&mut a, "FF CA F6 00 00"), [0x00, 0x90, 0x00]);
    // The phone's checks, in the order of phone link §8.5 to §8.7.
    for (command, answer) in [
        // READ BINARY: to the end with Le 00; past it; beyond it; its forms.
        ("FF B0 00 06 00", "00 00 00 00 00 00 00 00 90 00"),
        ("FF B0 00 07 08", "00 00 00 00 62 82"),
        ("FF B0 00 08 04", "6A 82"),
        ("FF B0 00 00 00 01 01", "67 00"),
        ("FF B0 00 00", "67 00"),
        // UPDATE BINARY: a block the card doesn't have before a wrong length.
        ("FF D6 00 08 02 AA BB", "6A 82"),
        ("FF D6 00 03 02 AA BB", "67 00"),
        // LOAD KEYS, checked; GENERAL AUTHENTICATE isn't for this card.
        ("FF 82 00 00 06 A1 23 45 67 89 00", "90 00"),
        ("FF 82 80 00 06 A1 23 45 67 89 00", "69 83"),
        ("FF 82 00 10 06 A1 23 45 67 89 00", "69 88"),
        ("FF 82 00 00 05 A1 23 45 67 89", "69 89"),
        ("FF 86 00 00 05 01 00 04 60 00", "6A 81"),
        // FF C2: P1-P2 before the form, then the objects, the first refused by its number.
        ("FF C2 01 01", "6B 00"),
        ("FF C2 00 02 05 95 03 02 20 00", "6A 81"),
        ("FF C2 00 01", "67 00"),
        (
            "FF C2 00 00 05 80 03 00 00 00",
            "C0 03 00 90 00 80 03 01 00 00 90 00",
        ),
        ("FF C2 00 00 02 81 00", "C0 03 00 90 00 90 00"),
        ("FF C2 00 01 06 00 95 03 02 20 00", "C0 03 00 6A 80 90 00"),
        ("FF C2 00 01 04 90 02 00 00", "C0 03 00 6A 80 90 00"),
        ("FF C2 00 01 06 95 01 AA 95 01 AA", "C0 03 02 6A 81 90 00"),
        (
            "FF C2 00 01 08 90 02 00 01 95 02 02 2B",
            "C0 03 01 6A 81 90 00",
        ),
        (
            "FF C2 00 01 07 95 03 02 20 00 91 00",
            "C0 03 02 67 00 90 00",
        ),
        // An ISO/IEC 15693 Read Single Block, by a frame; one the card doesn't answer.
        (
            "FF C2 00 01 05 95 03 02 20 01",
            "C0 03 00 90 00 97 05 00 01 02 03 04 90 00",
        ),
        (
            "FF C2 00 01 05 95 03 02 20 09",
            "C0 03 00 90 00 97 02 01 10 90 00",
        ),
        ("FF C2 00 01 03 95 01 AA", "C0 03 01 64 01 90 00"),
    ] {
        let want = crate::scenario::parse_hex(answer).ok();
        assert_eq!(Some(send(&mut a, command)), want, "{command}");
    }
    // The phone link's example: a frame 02 20 00 (Read Single Block, block 0), a timer of 20 ms.
    let answer = send(
        &mut a,
        "FF C2 00 01 0C 5F 46 04 20 4E 00 00 95 03 02 20 00 00",
    );
    assert_eq!(
        answer,
        [0xC0, 0x03, 0x00, 0x90, 0x00, 0x97, 0x05, 0x00, 0x41, 0x50, 0x44, 0x55, 0x90, 0x00]
    );
    let e = a.transcript.entries().last().expect("the exchange").clone();
    let detail = super::detail::detail_text(&e);
    for part in [
        "Transceive",
        "Timer",
        "Generic error status",
        "Card's answer",
    ] {
        assert!(detail.contains(part), "{part}: {detail}");
    }
    let (note, _, _) = card_info_of(&mut a, "demo-storage-card");
    assert!(
        note.starts_with(&format!(
            "Card info, {}: an NFC-V storage card, UID A1 23 45 67 89 AB 41 F0.",
            crate::demo::TAG_READER
        )),
        "{note}"
    );
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
}

/// Asks Card info of the reader chosen, with a log: the note's text, its detail as copied,
/// and the log.
fn card_info_of(a: &mut ApduStudio, name: &str) -> (String, String, String) {
    let dir = std::env::temp_dir().join(format!("apdu-studio-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let logp = dir.join("card-info.log");
    a.log = Some(Journal::create(&logp).expect("log"));
    a.do_card_info();
    a.settle();
    a.log = None;
    let log = std::fs::read_to_string(&logp).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let e = a.transcript.entries().last().expect("a note");
    (last_note(a), super::detail::detail_text(e), log)
}

/// Card info through a phone: what the phone told of its card, decoded by ISO/IEC 14443-3, with
/// no connection and nothing sent. The exchanges show one line, and the detail, which opens on
/// it, lays the fields out in columns as an ATR's, then the ATR the phone built, decoded (as a
/// note's text, the fields were hard to read). The log keeps it all.
#[test]
fn card_info_through_a_phone_decodes_what_the_phone_told() {
    let mut a = with_demo_phone();
    a.choose_reader(2);
    let (note, detail, log) = card_info_of(&mut a, "phone-card-info");
    let reader = crate::demo::PHONE_READER;
    assert_eq!(
        note,
        format!(
            "Card info, {reader}: a type A card that takes APDUs, UID 08 A1 23 45. Select it for \
             the details."
        )
    );
    assert_eq!(
        a.transcript.selected,
        a.transcript.last_id(),
        "shown at once"
    );
    let atr = "3B 84 80 01 41 50 44 55 05";
    let lines: Vec<String> = detail
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        lines[0],
        "As the phone gives it (the SAK of the last cascade level):"
    );
    for (line, part) in lines[1..].iter().zip([
        "08 A1 23 45 UID 4 bytes (single size): UID0 08, the rest drawn at random by the card",
        "04 00 ATQA Answer to request",
        "04 b8 to b1 A UID of 4 bytes (single size); bit frame anticollision: b3 set",
        "00 b16 to b9",
        "20 SAK Select acknowledge: the UID is complete (b3 clear); the card follows ISO/IEC \
         14443-4 (b6 set)",
        "41 50 44 55 Historical bytes",
        "3B 84 80 01 41 50 44 55 05",
        "ATR As the phone built it",
        "Longest command",
    ]) {
        assert!(line.starts_with(part), "{part}: {detail}");
    }
    assert!(
        detail.contains(&format!("ATR of {reader}: {atr}")),
        "{detail}"
    );
    // The log: the line without its hint, the fields aligned in columns, the ATR decoded.
    assert!(
        log.contains(&format!(
            "info    Card info, {reader}: a type A card that takes APDUs, UID 08 A1 23 45. As the \
             phone gives it (the SAK of the last cascade level):"
        )),
        "{log}"
    );
    assert!(!log.contains("Select it"), "{log}");
    for part in ["08 A1 23 45", "Historical bytes", "Longest command", "TS"] {
        assert!(log.contains(part), "{part}: {log}");
    }
    assert!(log.contains(&format!("ATR {atr}")), "{log}");
    assert!(!a.card_open, "no connection made for it");
    assert!(messages(&a).is_empty(), "{:?}", messages(&a));
    assert_eq!(a.status, "Card info read.");
    for dark in [false, true] {
        draw(&mut a, dark, 2);
        draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
    }
    // No card on the phone: the line alone, with nothing to select.
    let (note, detail, _) = {
        let (mut a, sim) = on_the_phone_with_its_card();
        sim.lay(false);
        a.settle();
        card_info_of(&mut a, "phone-no-card-info")
    };
    assert_eq!(
        note,
        format!("Card info, {reader}: no card is on the phone.")
    );
    assert_eq!(detail, "");
}

/// Card info of a type B card through a phone: its PUPI, application data and protocol
/// information, each byte of the last decoded under it, laid out in the detail's columns.
#[test]
fn card_info_of_a_type_b_card_lays_out_its_protocol_information() {
    use crate::reader::phone::simulated::{Simulated, TypeA};
    // Made up for ApduStudio: the historical bytes PC/SC part 3 builds of the application
    // data A1 23 45 67, the protocol information 00 81 71, and no MBLI.
    let card = TypeA {
        uid: vec![0xA1, 0x23, 0x45, 0x67],
        historical: vec![0xA1, 0x23, 0x45, 0x67, 0x00, 0x81, 0x71, 0x00],
    };
    let reader = Simulated::reader_for(&card);
    let sim = Simulated::new(card, reader).type_b([0xA1, 0x23, 0x45, 0x67], vec![0x00, 0x81, 0x71]);
    let phones = crate::reader::phone::Phones::default();
    phones.add_simulated(crate::demo::PHONE, std::sync::Arc::new(sim));
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    let (note, detail, log) = card_info_of(&mut a, "type-b-card-info");
    assert_eq!(
        note,
        format!(
            "Card info, {}: a type B card that takes APDUs, PUPI A1 23 45 67. Select it for the \
             details.",
            crate::demo::PHONE_READER
        )
    );
    let lines: Vec<String> = detail
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(lines[0], "As the phone gives it:");
    for (line, part) in lines[1..].iter().zip([
        "A1 23 45 67 PUPI",
        "A1 23 45 67 Application data",
        "00 81 71 Protocol information",
        "00 Bit rates",
        "81 Frame size, protocol type",
        "71 FWI, ADC, FO",
        "3B 88 80 01 A1 23 45 67 00 81 71 00",
        "ATR",
        "Longest command",
    ]) {
        assert!(line.starts_with(part), "{part}: {detail}");
    }
    assert!(log.contains("Protocol information"), "{log}");
    for dark in [false, true] {
        draw(&mut a, dark, 2);
        draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
    }
}

/// Card info of an NFC-F storage card: its IDm, PMm and system code as bytes, the ATR the
/// phone built, the longest command it takes for the card and the longest frame it sends it.
/// The line holds the IDm, for Find and the saved exchanges.
#[test]
fn card_info_of_an_nfc_f_storage_card() {
    use crate::reader::phone::codec::Tech;
    use crate::reader::phone::simulated::{Simulated, TypeA};
    let card = TypeA {
        uid: vec![0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF],
        historical: Vec::new(),
    };
    let reader = Simulated::reader_for(&card);
    let f = Tech::F {
        pmm: [0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x02, 0x03],
        system_code: [0xA1, 0x23],
    };
    let sim = Simulated::new(card, reader).storage(f, 255, [0x00, 0x3B]);
    let phones = crate::reader::phone::Phones::default();
    phones.add_simulated(crate::demo::PHONE, std::sync::Arc::new(sim));
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    let (note, detail, _) = card_info_of(&mut a, "nfc-f-card-info");
    assert_eq!(
        note,
        format!(
            "Card info, {}: an NFC-F storage card, IDm 01 23 45 67 89 AB CD EF. Select it for \
             the details.",
            crate::demo::PHONE_READER
        )
    );
    let e = a.transcript.entries().last().expect("the note").clone();
    let Body::Note { atrs, told, .. } = &e.body else {
        panic!("a note: {e:?}")
    };
    assert!(!atrs.is_empty() && told.is_some(), "the ATR and a tree");
    assert_eq!(a.transcript.selected, Some(e.id));
    let flat = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    for part in [
        "System code",
        "Longest command 285 bytes",
        "Longest frame 255 bytes",
    ] {
        assert!(flat.contains(part), "{part}: {detail}");
    }
    for dark in [false, true] {
        let drawn = draw(&mut a, dark, 2);
        for part in ["As the phone gives it", "IDm", "PMm", "System code"] {
            assert!(drawn.contains(part), "{part}: {drawn}");
        }
    }
    // Copy, Save and Find have the line with its IDm, without the hint.
    let saved = a.transcript.to_text();
    assert!(
        saved.contains("an NFC-F storage card, IDm 01 23 45 67 89 AB CD EF."),
        "{saved}"
    );
    assert!(!saved.contains("Select it"), "{saved}");
    a.filter.text = "0123456789abcdef".into();
    assert!(a.filter.matches(&e));
    a.filter.text = "select it".into();
    assert!(!a.filter.matches(&e), "the hint isn't searched");
}

/// A phone refuses a USB reader's escape commands, in its words; closing with the window's
/// choice, Power down, which a phone can't do, goes at once (Disconnect:
/// `disconnect_from_a_phone_with_power_down_chosen_resets_the_card`).
#[test]
fn a_phone_refuses_escape_commands_and_closing_goes_at_once() {
    let mut a = on_the_phone();
    // The escape field's commands are a USB reader's: refused, without the driver's hint.
    a.escape_text = "01 02".into();
    a.do_escape();
    a.settle();
    let m = messages(&a);
    // The code is the system's: pcsc-lite's SCARD_E_UNSUPPORTED_FEATURE isn't Windows'.
    let refused = format!(
        "Phone Demo (NFC) refused the escape command 01 02: A phone reader takes no escape \
         commands (SCARD_E_UNSUPPORTED_FEATURE, 0x{:08X}).",
        crate::reader::Error::UnsupportedFeature as u32
    );
    assert!(m.contains(&refused), "{m:?}");
    // Closing with the window's choice, Power down: the card is reset instead, and the window
    // closes at once.
    a.begin_quit();
    let t = Instant::now();
    draw(&mut a, false, 3);
    a.settle();
    draw(&mut a, false, 2);
    assert!(a.may_close, "{}", a.status);
    assert!(t.elapsed() < QUIT_WAIT, "{:?}", t.elapsed());
}

/// A phone that stopped pairing as the person accepted it: its notice takes the yes back, in
/// the settings and the readers. A phone kept before gets its entry back, name, date and
/// place; a new one is forgotten. The log pane says so.
#[test]
fn a_yes_the_phone_did_not_hear_is_taken_back() {
    use crate::reader::phone::connection::Notice;
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::Fingerprint;
    let dir = std::env::temp_dir().join(format!("apdu-studio-take-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let phone = |device: &str, b: u8| Paired {
        device: device.into(),
        fingerprint: Fingerprint([b; 32]),
        paired: "2026-12-01".into(),
        last_linked: String::new(),
    };
    let s = Settings {
        phones: vec![phone("Pixel 6", 7), phone("Pixel 7", 0xA2)],
        ..Settings::default()
    };
    settings::save(&path, &s).expect("saved");
    let f = FakeSystem::with_card(READER, &ATR);
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.settings = Some(path.clone());
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(o, opener, phones.clone());
    a.settle();
    phones.set_paired(&s.phones);
    let say = "The phone stopped pairing as you accepted it: nothing was paired.";
    let yes_then_bye = |a: &mut ApduStudio, fp: Fingerprint| {
        let (ask, _pairings) = pair_asked(fp);
        let ask = phones::PairAsk::asked(ask, &a.settings.phones);
        a.answered(dialogs::Dialog::Pair(ask), true, false);
        assert_ne!(settings::load(&path).0.phones, s.phones, "kept by the yes");
        a.phone_notice(Notice {
            say: Some(say.into()),
            warning: true,
            log: "The phone stopped pairing.".into(),
            update: None,
            undo: Some(fp),
            forgotten: None,
            linked: None,
        });
    };
    // Pixel 6, kept before, pairs again: the yes moved and dated its entry; it is back.
    yes_then_bye(&mut a, Fingerprint([7; 32]));
    assert_eq!(settings::load(&path).0.phones, s.phones);
    assert!(phones.is_paired(&Fingerprint([7; 32])));
    // A new phone: forgotten.
    yes_then_bye(&mut a, Fingerprint([9; 32]));
    assert_eq!(settings::load(&path).0.phones, s.phones);
    assert!(!phones.is_paired(&Fingerprint([9; 32])));
    assert!(a.transcript.notes(Level::Warning).iter().any(|n| n == say));
    // No yes kept for that phone (not expected): it is forgotten, and the log says so.
    let logp = dir.join("phones.log");
    a.log = Some(Journal::create(&logp).expect("log"));
    a.phone_notice(Notice {
        say: Some(say.into()),
        warning: true,
        log: "The phone stopped pairing.".into(),
        update: None,
        undo: Some(Fingerprint([0xA2; 32])),
        forgotten: None,
        linked: None,
    });
    a.log = None;
    assert_eq!(settings::load(&path).0.phones, [phone("Pixel 6", 7)]);
    let log = std::fs::read_to_string(&logp).unwrap();
    assert!(
        log.contains("No yes to the phone with fingerprint"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A phone that forgot this PC is forgotten here too (§4.4); a phone that linked keeps the day,
/// which the Phones dialog shows (§4.3). The time a card has for each command is the dialog's:
/// the phones get it at once, the settings once the field is left, the next window at start
/// (§9.3).
#[test]
fn a_phone_that_forgot_this_pc_is_forgotten_one_that_linked_keeps_the_day() {
    use crate::reader::phone::connection::Notice;
    use crate::reader::phone::pairing::{self, Paired};
    use crate::reader::phone::tls::Fingerprint;
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("apdu-studio-phone-days-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let phone = |device: &str, b: u8| Paired {
        device: device.into(),
        fingerprint: Fingerprint([b; 32]),
        paired: "2026-12-01".into(),
        last_linked: String::new(),
    };
    let s = Settings {
        phones: vec![phone("Pixel 6", 7), phone("Pixel 7", 0xA2)],
        ..Settings::default()
    };
    settings::save(&path, &s).expect("saved");
    let window = |phones: &crate::reader::phone::Phones| {
        let f = FakeSystem::with_card(READER, &ATR);
        let mut o = opts();
        o.settings = Some(path.clone());
        let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
        let mut a = ApduStudio::create_with(o, opener, phones.clone());
        a.settle();
        a
    };
    let phones = crate::reader::phone::Phones::default();
    let mut a = window(&phones);
    phones.set_paired(&s.phones);
    let notice = |forgotten, linked| Notice {
        say: None,
        warning: false,
        log: "A link's notice.".into(),
        update: None,
        undo: None,
        forgotten,
        linked,
    };
    let today = pairing::today();
    a.phone_notice(notice(None, Some(Fingerprint([0xA2; 32]))));
    let kept = settings::load(&path).0.phones;
    assert_eq!(kept[1].last_linked, today);
    assert_eq!(kept[0].last_linked, "", "the other phone's day stays");
    // Forgotten on the phone, while linked: forgotten here too.
    let logp = dir.join("phones.log");
    a.log = Some(Journal::create(&logp).expect("log"));
    a.phone_notice(notice(Some(Fingerprint([7; 32])), None));
    a.log = None;
    let kept = settings::load(&path).0.phones;
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        (kept[0].device.as_str(), kept[0].last_linked.as_str()),
        ("Pixel 7", today.as_str())
    );
    assert!(!phones.is_paired(&Fingerprint([7; 32])));
    let log = std::fs::read_to_string(&logp).unwrap();
    assert!(
        log.contains("Pixel 6 (fingerprint 0707 0707 0707 0707) is forgotten here too."),
        "{log}"
    );
    // The dialog shows the day the phone last linked, written as the exchanges write theirs.
    a.open_phones();
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let written = super::local_time::written_day(&today, false);
    assert!(!written.contains('-'), "{written}");
    assert!(!d.find(&format!("last linked {written}")).is_empty());
    assert!(!d.find("Time a card has for each command").is_empty());
    // The time for a command: the phones get it at once, the file once the field is left.
    assert_eq!(phones.timeout(), Duration::from_secs(10));
    a.set_phone_time(2.5);
    assert_eq!(phones.timeout(), Duration::from_millis(2_500));
    d.frame(&mut a, 0.05, Vec::new());
    assert_eq!(settings::load(&path).0.phone_timeout, Some(2_500));
    let next = crate::reader::phone::Phones::default();
    drop(window(&next));
    assert_eq!(
        next.timeout(),
        Duration::from_millis(2_500),
        "the next window's"
    );
    // Back to the default: the file no longer names it.
    a.set_phone_time(10.0);
    d.frame(&mut a, 0.05, Vec::new());
    assert_eq!(settings::load(&path).0.phone_timeout, None);
    assert_eq!(phones.timeout(), Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Phones dialog: listening lists the paired phones as readers, unavailable until they
/// link; Forget takes one away; stopping takes them all away. The settings keep the phones.
#[test]
fn listening_lists_the_paired_phones_and_forget_takes_one_away() {
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::Fingerprint;
    let dir = std::env::temp_dir().join(format!("apdu-studio-phones-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let paired = Settings {
        phones: vec![Paired {
            device: "Pixel 6".into(),
            fingerprint: Fingerprint([0xA1; 32]),
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }],
        ..Settings::default()
    };
    settings::save(&path, &paired).expect("saved");
    let f = FakeSystem::with_card(READER, &ATR);
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.settings = Some(path.clone());
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(o, opener, phones);
    a.settle();
    assert_eq!(a.readers, [READER], "not listening: no phone");
    a.phone.bind = (crate::reader::phone::listener::Bind::Loopback, Some(0));
    a.open_phones();
    a.listen_for_phones(true);
    assert!(a.phones_listening().is_some(), "{:?}", messages(&a));
    // The identity is made once, beside these settings (the person's own: in their local
    // folder).
    assert!(dir.join(crate::reader::phone::tls::IDENTITY_FILE).exists());
    draw(&mut a, true, 2);
    a.settle();
    assert_eq!(a.readers, [READER, "Phone Pixel 6 (NFC)"]);
    a.choose_reader(1);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(!a.card_open, "not linked: no connection");
    assert_eq!(
        a.status,
        "Phone Pixel 6 isn't linked: open ApduStudio for Android on it \
         (SCARD_E_READER_UNAVAILABLE, 0x80100017)"
    );

    // Paired a moment ago: its pairing's token would answer it paired again, for 120 s.
    let listening = a.listening_for_test().unwrap();
    let token = listening.pair().unwrap().token;
    let now = std::time::Instant::now();
    let phone = Fingerprint([0xA1; 32]);
    let pair_again = || listening.pairings().pair(phone, &token, 2, now);
    let crate::reader::phone::pairing::Turn::Ask { question, .. } = pair_again() else {
        panic!("a question")
    };
    assert!(listening
        .pairings()
        .answer(question, Some("Pixel 6".into()), now));
    assert!(matches!(
        pair_again(),
        crate::reader::phone::pairing::Turn::Again { .. }
    ));

    a.forget_phone_for_test("Pixel 6");
    // Forgotten: the token no longer pairs it again.
    let listening = a.listening_for_test().unwrap();
    assert!(matches!(
        listening.pairings().pair(phone, &token, 3, now),
        crate::reader::phone::pairing::Turn::NoPairing
    ));
    draw(&mut a, false, 2);
    a.settle();
    assert_eq!(a.readers, [READER]);
    assert!(
        settings::load(&path).0.phones.is_empty(),
        "forgotten in the file"
    );
    a.listen_for_phones(false);
    assert!(a.phones_listening().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Turning listening off said only that the phone's reader was no longer listed, then "No smart
/// card reader found. Plug one in", which a phone can't be. The exchanges now say listening is
/// off and which phones were told (`bye` `closing`), the closed connection says why, and with
/// phones paired, no reader points to Phones....
#[test]
fn turning_listening_off_says_so_and_points_to_phones() {
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::Fingerprint;
    const HINT: &str = "No smart card reader found. Plug one in, then Refresh. Or, for a paired \
                        phone, turn listening for phones on in Phones...";
    let dir = std::env::temp_dir().join(format!("apdu-studio-phones-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let fingerprint = Fingerprint([0xA1; 32]);
    let paired = Settings {
        phones: vec![Paired {
            device: "Pixel 6".into(),
            fingerprint,
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }],
        ..Settings::default()
    };
    settings::save(&path, &paired).expect("saved");
    // No USB reader: only the phone's, while ApduStudio listens.
    let f = FakeSystem::default();
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.settings = Some(path.clone());
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(o, opener, phones.clone());
    a.settle();
    assert!(a.readers.is_empty());
    assert_eq!(a.status, HINT);

    a.phone.bind = (crate::reader::phone::listener::Bind::Loopback, Some(0));
    a.listen_for_phones(true);
    assert!(a.phones_listening().is_some(), "{:?}", messages(&a));
    // Linked, with its card: connected.
    assert!(phones.linked(&fingerprint, std::sync::Arc::new(crate::demo::phone())));
    draw(&mut a, false, 2);
    a.settle();
    assert_eq!(a.readers, ["Phone Pixel 6 (NFC)"]);
    a.choose_reader(0);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "{}", a.status);

    a.listen_for_phones(false);
    // A link made up for the test, with no connection: no `bye` went out.
    assert_eq!(
        last_note(&a),
        "Listening for phones is off: the link to Pixel 6 ended."
    );
    draw(&mut a, false, 2);
    a.settle();
    assert!(a.readers.is_empty() && !a.card_open, "{}", a.status);
    assert_eq!(
        messages(&a),
        [
            "Phone Pixel 6 (NFC) is no longer listed, as ApduStudio no longer listens for phones: \
             its connection is closed.",
            HINT
        ]
    );

    // Nothing linked: listening off says no more.
    a.listen_for_phones(true);
    a.listen_for_phones(false);
    assert_eq!(last_note(&a), "Listening for phones is off.");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Listening off names as told only the phones whose `bye` `closing` went out.
#[test]
fn listening_off_says_who_was_told() {
    use crate::app::phones::listening_off;
    let v = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(listening_off(&[], &[]), "Listening for phones is off.");
    assert_eq!(
        listening_off(&v(&["Pixel 6"]), &[]),
        "Listening for phones is off: Pixel 6 was told, and its link ended."
    );
    assert_eq!(
        listening_off(&[], &v(&["Pixel 6"])),
        "Listening for phones is off: the link to Pixel 6 ended."
    );
    assert_eq!(
        listening_off(&v(&["Pixel 6", "Pixel 7"]), &v(&["Tab", "Pixel 8"])),
        "Listening for phones is off: Pixel 6, Pixel 7 were told, and their links ended; the \
         links to Tab, Pixel 8 ended."
    );
}

/// New identity: a new key, kept where the last was; every paired phone is forgotten, and
/// listening goes on with the new key.
#[test]
fn a_new_identity_forgets_the_phones_and_listening_goes_on() {
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::{self, Fingerprint, Identity};
    let dir = std::env::temp_dir().join(format!("apdu-studio-renew-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("ApduStudio.toml");
    let paired = Settings {
        phones: vec![Paired {
            device: "Pixel 6".into(),
            fingerprint: Fingerprint([0xA1; 32]),
            paired: "2026-12-19".into(),
            last_linked: String::new(),
        }],
        ..Settings::default()
    };
    settings::save(&path, &paired).expect("saved");
    let f = FakeSystem::with_card(READER, &ATR);
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.settings = Some(path.clone());
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(o, opener, phones);
    a.settle();
    a.phone.bind = (crate::reader::phone::listener::Bind::Loopback, Some(0));
    a.open_phones();
    a.listen_for_phones(true);
    let key = tls::identity_path(&path);
    let before = Identity::load(&key).unwrap().fingerprint;
    a.new_phone_identity();
    let after = Identity::load(&key).unwrap().fingerprint;
    assert_ne!(after, before);
    assert!(a.phones_listening().is_some(), "still listening");
    assert!(settings::load(&path).0.phones.is_empty(), "forgotten");
    assert!(
        a.transcript.notes(Level::Info).iter().any(|n| n
            == &format!(
                "ApduStudio has a new identity for the phones, fingerprint {}. Forgotten, to \
                 pair again: Pixel 6; forget this PC in their app as well.",
                after.short()
            )),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    a.listen_for_phones(false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A question to the person about a phone asking to pair, as the link brings it: the phone
/// `phone` presented an open pairing's token on connection 1.
fn pair_asked(
    phone: crate::reader::phone::tls::Fingerprint,
) -> (
    crate::reader::phone::listener::Ask,
    std::sync::Arc<std::sync::Mutex<crate::reader::phone::pairing::Pairings>>,
) {
    use crate::reader::phone::listener::{Ask, Question};
    use crate::reader::phone::pairing::{Offer, Pairings, Turn};
    use crate::reader::phone::tls::Fingerprint;
    let pairings: std::sync::Arc<std::sync::Mutex<Pairings>> = Default::default();
    let offer = Offer::open(Vec::new(), 7816, Fingerprint([0x90; 32])).unwrap();
    let token = offer.token;
    pairings.lock().unwrap().offer(offer);
    let turn = pairings
        .lock()
        .unwrap()
        .pair(phone, &token, 1, std::time::Instant::now());
    let Turn::Ask {
        comparison,
        question,
        ..
    } = turn
    else {
        panic!("a question")
    };
    let ask = Ask {
        device: "Pixel 6".into(),
        fingerprint: phone,
        comparison,
        question: Question::new(pairings.clone(), question),
    };
    (ask, pairings)
}

/// A phone asking to pair: the window asks, and Pair keeps it, under a name of its own; No
/// refuses it, and the phone is told. A question withdrawn goes, and keeps nothing.
#[test]
fn a_phone_asking_to_pair_is_asked_and_kept_once_the_person_says_so() {
    use crate::reader::phone::pairing::Told;
    use crate::reader::phone::tls::Fingerprint;
    let mut a = with_demo_phone();
    let (ask, pairings) = pair_asked(Fingerprint([7; 32]));
    let ask = phones::PairAsk::asked(ask, &a.settings.phones);
    assert_eq!(ask.shown, "Pixel 6");
    a.dialogs.push_front(dialogs::Dialog::Pair(ask));
    draw(&mut a, false, 2);
    let d = a.dialogs.pop_front().expect("the question");
    a.answered(d, true, false);
    assert_eq!(
        pairings.lock().unwrap().hear(1),
        Some(Told::Answer(Some("Pixel 6".into())))
    );
    assert_eq!(a.settings.phones.len(), 1);
    assert_eq!(a.settings.phones[0].fingerprint, Fingerprint([7; 32]));
    // The same phone pairing again keeps its name; another under the same name gets a name
    // of its own. Refused.
    let (ask, _) = pair_asked(Fingerprint([7; 32]));
    assert_eq!(
        phones::PairAsk::asked(ask, &a.settings.phones).shown,
        "Pixel 6"
    );
    let (ask, pairings) = pair_asked(Fingerprint([8; 32]));
    let ask = phones::PairAsk::asked(ask, &a.settings.phones);
    assert_eq!(ask.shown, "Pixel 6 (2)");
    a.answered(dialogs::Dialog::Pair(ask), false, false);
    assert_eq!(pairings.lock().unwrap().hear(1), Some(Told::Answer(None)));
    assert_eq!(a.settings.phones.len(), 1);
    assert!(
        messages(&a)
            .last()
            .is_some_and(|m| m == "Pixel 6 (2) wasn't paired: you said no."),
        "{:?}",
        messages(&a)
    );
    // A question withdrawn (another device, the time, a new pairing) leaves the window.
    let (ask, pairings) = pair_asked(Fingerprint([9; 32]));
    let ask = phones::PairAsk::asked(ask, &a.settings.phones);
    a.dialogs.push_front(dialogs::Dialog::Pair(ask));
    draw(&mut a, false, 1);
    assert!(matches!(a.dialogs.front(), Some(dialogs::Dialog::Pair(_))));
    pairings.lock().unwrap().close();
    draw(&mut a, false, 1);
    assert!(
        !a.dialogs
            .iter()
            .any(|d| matches!(d, dialogs::Dialog::Pair(_))),
        "withdrawn"
    );
    // A yes too late keeps nothing.
    let (ask, pairings) = pair_asked(Fingerprint([9; 32]));
    let ask = phones::PairAsk::asked(ask, &a.settings.phones);
    pairings.lock().unwrap().close();
    a.answered(dialogs::Dialog::Pair(ask), true, false);
    assert_eq!(a.settings.phones.len(), 1);
    assert!(
        messages(&a).last().is_some_and(|m| m
            == "The question about Pixel 6 (2) was withdrawn before your answer: nothing was \
                paired."),
        "{:?}",
        messages(&a)
    );
}

/// An agent's command to a phone goes through the same guard and approval as to any reader:
/// the phone approves nothing.
#[test]
fn an_agent_s_verify_to_a_phone_waits_for_the_person() {
    let mut a = with_demo_phone();
    let r = agent(
        &mut a,
        "connect",
        serde_json::json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    // Reading goes at once.
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 A4 04 00 06 F0 41 50 44 55 01" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(a.dialogs.is_empty());
    // VERIFY waits: refused, then sent.
    let verify = "00 20 00 80 04 31 32 33 34";
    let rx = a.agent_test_call("send", serde_json::json!({ "command": verify }));
    assert_eq!(
        approve(&mut a, false, false),
        vec![vec![0x00, 0x20, 0x00, 0x80, 0x04, 0x31, 0x32, 0x33, 0x34]]
    );
    let r = agent_reply(&mut a, &rx);
    assert!(
        r.error && r.text.contains("The person refused"),
        "{}",
        r.text
    );
    let rx = a.agent_test_call("send", serde_json::json!({ "command": verify }));
    approve(&mut a, true, false);
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("Status word 63C2"), "{}", r.text);
}

/// `--show card-info`, with `--demo`: the demo's phone chosen and connected, its Card info shown
/// in the detail, for a capture; without `--demo`, left aside with a word.
#[test]
fn show_card_info_opens_the_demo_phone_s_card_info() {
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.demo = true;
    o.show = Some(crate::Show::CardInfo);
    let mut a = ApduStudio::create_with(o, crate::demo::opener(&phones), phones);
    a.settle();
    assert_eq!(a.reader_name(), crate::demo::PHONE_READER);
    assert!(a.card_open, "{}", a.status);
    let note = last_note(&a);
    assert!(
        note.starts_with(&format!(
            "Card info, {}: a type A card",
            crate::demo::PHONE_READER
        )),
        "{note}"
    );
    assert_eq!(a.transcript.selected, a.transcript.last_id());
    for dark in [false, true] {
        draw(&mut a, dark, 2);
    }
    // The phone's link lists the readers again: their count doesn't take the status's place.
    a.settle();
    assert_eq!(a.status, "Card info read.");

    let mut o = opts();
    o.show = Some(crate::Show::CardInfo);
    let a = ApduStudio::create(o, FakeSystem::with_card(READER, &ATR).opener());
    assert!(messages(&a).iter().any(|m| m.contains("--demo only")));
}

/// `--demo --show pairing`: the Phones dialog with a sample code, over the window connected to
/// the phone, in both themes; without `--demo` the option is said and left aside.
#[test]
fn the_phones_dialog_and_the_pairing_draw_in_both_themes() {
    let phones = crate::reader::phone::Phones::default();
    let mut o = opts();
    o.demo = true;
    o.show = Some(crate::Show::Pairing);
    let mut a = ApduStudio::create_with(o, crate::demo::opener(&phones), phones);
    a.settle();
    assert!(
        matches!(a.dialogs.front(), Some(dialogs::Dialog::Phones)),
        "{}",
        a.status
    );
    assert!(a.phone_pairing_shown());
    a.choose_reader(2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    for dark in [false, true] {
        let drawn = draw(&mut a, dark, 3);
        // The PC's fingerprint is named as the phone and the phone link's document name it.
        assert!(drawn.contains("\nFingerprint\n"), "{drawn}");
        assert!(!drawn.contains("\nCertificate\n"), "{drawn}");
        draw_at(&mut a, dark, 2, MIN_WINDOW_SIZE);
    }
    assert!(a.phone_pairing_shown(), "the sample stays");
    assert!(a.phones_listening().is_none(), "the demo listens for none");
    // Closed with Esc: the pairing goes with it.
    a.answered(dialogs::Dialog::Phones, true, false);
    a.dialogs.clear();
    a.open_phones();
    for dark in [false, true] {
        draw(&mut a, dark, 2);
    }

    let mut o = opts();
    o.show = Some(crate::Show::Pairing);
    let a = ApduStudio::create(o, FakeSystem::with_card(READER, &ATR).opener());
    assert!(a.dialogs.is_empty());
    assert!(messages(&a).iter().any(|m| m.contains("--demo only")));
}

/// An agent's connect to the demo's storage card tells what the phone told of it, and the
/// window's connection keeps it for its scripts; nothing is sent, nothing asked.
#[test]
fn an_agent_s_connect_tells_the_card_s_facts_and_the_window_keeps_them() {
    let mut a = with_demo_phone();
    let r = agent(&mut a, "readers", serde_json::json!({}));
    assert!(
        r.text.ends_with(
            "\n   Contactless: an NFC-V storage card, UID A1 23 45 67 89 AB 41 F0; DSFID 00, \
             response flags 00"
        ),
        "{}",
        r.text
    );
    let r = agent(
        &mut a,
        "connect",
        serde_json::json!({ "reader": crate::demo::TAG_READER }),
    );
    assert!(
        r.text
            .contains("\nContactless: an NFC-V storage card, UID A1 23 45 67 89 AB 41 F0\n"),
        "{}",
        r.text
    );
    let data = r.data.expect("structured");
    assert_eq!(data["contactless"]["tech"], "NFC-V");
    assert_eq!(data["contactless"]["storage"], true);
    let kept = |a: &ApduStudio| a.card_info.as_ref().and_then(|c| c.contactless.clone());
    let facts = kept(&a).expect("the window keeps the facts");
    assert!(facts.storage);
    assert_eq!(facts.facts.tag.uid, crate::demo::TAG_UID);
    // The agent's next call is lent them with the connection, and gives them back.
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "FF CA 00 00 00" }),
    );
    assert!(!r.error, "{}", r.text);
    assert_eq!(kept(&a), Some(facts));
    assert!(a.dialogs.is_empty());
}

/// The demo's window, its agent connected to the demo's storage card.
fn on_the_demo_storage_card() -> ApduStudio {
    let mut a = with_demo_phone();
    let r = agent(
        &mut a,
        "connect",
        serde_json::json!({ "reader": crate::demo::TAG_READER }),
    );
    assert!(!r.error, "{}", r.text);
    a
}

/// Draws the approval an agent's `command` asks, and gives the frame drawn with it.
fn approval_drawn(
    a: &mut ApduStudio,
    command: &str,
) -> (std::sync::mpsc::Receiver<serde_json::Value>, Driven) {
    let rx = a.agent_test_call("send", serde_json::json!({ "command": command }));
    approval_asked(a);
    let mut d = Driven::new();
    d.frame(a, 0.05, Vec::new());
    d.frame(a, 0.05, Vec::new());
    (rx, d)
}

/// An agent's transparent exchange: the approval names its kind, shows the command whole, and
/// each frame the card would get whole, 16 bytes to a line, since the person judges the frames: a
/// second one after a timer too, and whatever P1 says. Data that don't all read as BER-TLV
/// objects show whole too, and say so. Nothing shows on hover only.
#[test]
fn an_approval_shows_every_frame_of_a_transparent_exchange() {
    let mut a = on_the_demo_storage_card();
    // Made up: a read of block 0, a timer, then a write of block 1.
    let (rx, d) = approval_drawn(
        &mut a,
        "FF C2 00 01 15 95 03 02 20 00 5F 46 04 20 4E 00 00 95 07 02 21 01 A1 23 45 67",
    );
    for said in [
        "PC/SC TRANSPARENT EXCHANGE (FF C2 00 01)",
        "FF C2 00 01 15 95 03 02 20 00 5F 46 04 20 4E 00\n00 95 07 02 21 01 A1 23 45 67",
        "frame 1 of 2 the card gets, 3 bytes",
        "02 20 00",
        "frame 2 of 2 the card gets, 7 bytes",
        "02 21 01 A1 23 45 67",
    ] {
        assert_eq!(d.find(said).len(), 1, "{said}");
    }
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    // Its text for the agent names the frames, shortened.
    a.agent_answered(ap, false, false);
    let r = agent_reply(&mut a, &rx);
    assert!(r.error, "{}", r.text);
    assert!(
        r.text
            .contains("TRANSPARENT EXCHANGE (FF C2 00 01) with 2 frames, the first 02 20 00"),
        "{}",
        r.text
    );

    // P1 01, which a phone refuses and a reader's firmware might not; data that end in bytes
    // that aren't an object.
    let (rx, d) = approval_drawn(&mut a, "FF C2 01 01 07 95 03 02 20 00 9F 7F");
    for said in [
        "PC/SC TRANSPARENT EXCHANGE (FF C2 01 01)",
        "FF C2 01 01 07 95 03 02 20 00 9F 7F",
        "the frame the card gets, 3 bytes",
        "02 20 00",
        "its data, 7 bytes, not all readable as BER-TLV",
        "95 03 02 20 00 9F 7F",
    ] {
        assert_eq!(d.find(said).len(), 1, "{said}");
    }
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// "For the session", a transparent exchange allows every frame, which its button and tooltip
/// say; and only that command of FF C2: MANAGE SESSION and INCREMENT / DECREMENT VALUE, whose P1
/// and P2 tell them apart, still ask.
#[test]
fn a_transparent_exchange_allowed_for_the_session_is_that_command_with_any_frame() {
    let mut a = on_the_demo_storage_card();
    let (_rx, d) = approval_drawn(&mut a, "FF C2 00 01 05 95 03 02 20 00");
    let button = "Allow PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) for the session, any frame";
    assert_eq!(d.find(button).len(), 1, "{button}");
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    let s = ap.for_session().expect("for the session");
    assert_eq!(s.key, [0xFF, 0xC2, 0x00, 0x01]);
    assert!(
        s.tip
            .contains("whatever frame it carries: one that writes, locks or presents a password"),
        "{}",
        s.tip
    );
    a.agent_answered(ap, true, true);
    let infos = a.transcript.notes(Level::Info);
    assert!(
        infos.iter().any(|m| m.starts_with(
            "Agents may send PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) with any frame to the card \
             on Phone Demo 2 (NFC)"
        )),
        "{infos:?}"
    );
    // Another frame, a write: no question.
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "FF C2 00 01 09 95 07 02 21 01 A1 23 45 67" }),
    );
    assert!(a.dialogs.is_empty(), "allowed: {}", r.text);
    // The supplement's other commands ask, each by its P1 and P2.
    for (command, button) in [
        (
            "FF C2 00 00 02 81 00",
            "Allow PC/SC MANAGE SESSION (FF C2 00 00) for the session",
        ),
        (
            "FF C2 00 03 03 A1 01 05",
            "Allow PC/SC INCREMENT / DECREMENT VALUE (FF C2 00 03) for the session",
        ),
        (
            "FF C2 01 01 05 95 03 02 20 00",
            "Allow PC/SC TRANSPARENT EXCHANGE (FF C2 01 01) for the session, any frame",
        ),
    ] {
        let (rx, d) = approval_drawn(&mut a, command);
        assert_eq!(d.find(button).len(), 1, "{button}");
        let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
            unreachable!()
        };
        assert!(
            ap.for_session().is_some_and(
                |s| s.tip.contains("CLA, INS, P1 and P2") || s.tip.contains("whatever frame")
            ),
            "{command}"
        );
        a.agent_answered(ap, false, false);
        assert!(agent_reply(&mut a, &rx).error, "{command}");
    }
}

/// "For the session", an FF C2 command is told apart by its P1 and P2 too: MANAGE SESSION
/// allowed, a transparent exchange still asks.
#[test]
fn manage_session_allowed_for_the_session_leaves_a_transparent_exchange_to_ask() {
    let mut a = on_the_demo_storage_card();
    let (rx, _) = approval_drawn(&mut a, "FF C2 00 00 02 81 00");
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    a.agent_answered(ap, true, true);
    let _ = agent_reply(&mut a, &rx);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "FF C2 00 00 02 81 00" }),
    );
    assert!(a.dialogs.is_empty(), "allowed: {}", r.text);
    let (rx, d) = approval_drawn(&mut a, "FF C2 00 01 05 95 03 02 20 00");
    let button = "Allow PC/SC TRANSPARENT EXCHANGE (FF C2 00 01) for the session, any frame";
    assert_eq!(d.find(button).len(), 1, "asked again");
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// An agent's UPDATE BINARY of a 16-byte block: all 21 bytes show, the last 5 on a second line.
#[test]
fn an_approval_shows_a_write_s_data_whole() {
    let mut a = on_the_demo_storage_card();
    let (rx, d) = approval_drawn(
        &mut a,
        "FF D6 00 04 10 A1 23 45 67 89 AB CD EF 01 23 45 67 89 AB CD EF",
    );
    for said in [
        "PC/SC UPDATE BINARY (FF D6)",
        "FF D6 00 04 10 A1 23 45 67 89 AB CD EF 01 23 45\n67 89 AB CD EF",
    ] {
        assert_eq!(d.find(said).len(), 1, "{said}");
    }
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// Waits for the approval the agent's call asks, and takes it from the dialogs, unanswered.
fn asked_approval(a: &mut ApduStudio) -> super::agent::Approval {
    approval_asked(a);
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.pop_front() else {
        unreachable!()
    };
    ap
}

/// On a PC/SC reader, nothing tells two cards of the same ATR apart but their connections: one
/// taken out ends its connection (SCARD_W_REMOVED_CARD). A card changed while the approval
/// showed, when the window can't look at the reader (its reader thread waits for the answer),
/// isn't allowed through the allowance given then: its own connection asks again.
#[test]
fn a_pc_sc_allowance_holds_for_its_connection_only() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    // Another card of the same ATR while the approval shows.
    f.set_card(None);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    a.agent_answered(ap, true, true);
    let r = agent_reply(&mut a, &rx);
    assert!(r.text.contains("SCARD_W_REMOVED_CARD"), "{}", r.text);
    assert_eq!(transmits(&f), 0, "nothing reached the other card");
    // The agent connects to it: asked again.
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
    assert_eq!(transmits(&f), 0);
}

/// The approval names the reader the command goes to, and "for the session" allows it to that
/// reader's card only: another reader with a card of the same ATR asks again, and so does the
/// reader once its card was taken out.
#[test]
fn an_approval_names_the_reader_and_its_allowance_stays_with_that_card() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader("Other Reader 1", &ATR);
    let mut a = connected(&f);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    assert_eq!(ap.to.reader, READER);
    assert_eq!(ap.to.atr.as_deref(), Some(&ATR[..]));
    assert_eq!(ap.to_whom(), format!("to the card in {READER}"));
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);
    let infos = a.transcript.notes(Level::Info);
    assert!(
        infos.iter().any(|m| m
            == &format!(
                "Agents may send VERIFY (00 20) to the card in {READER} until ApduStudio closes, \
                 the connection ends, or the card is taken out or changes."
            )),
        "{infos:?}"
    );
    let r = agent(&mut a, "send", serde_json::json!({ "command": VERIFY }));
    assert!(!r.error && a.dialogs.is_empty(), "allowed: {}", r.text);

    // Another reader, a card with the same ATR: asked again.
    let r = agent(
        &mut a,
        "connect",
        serde_json::json!({ "reader": "Other Reader 1" }),
    );
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    assert_eq!(ap.to.reader, "Other Reader 1");
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);

    // Back to the first reader, whose card the window saw taken out and put back: asked again.
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    a.observed(READER, true, ATR.to_vec(), 0);
    a.observed(READER, false, Vec::new(), 1);
    a.observed(READER, true, ATR.to_vec(), 2);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// On a phone, the approval says the reader is a phone's, and what was allowed for the session
/// ends once a card is laid on the phone again: another card of the same product has the same
/// ATR.
#[test]
fn a_phone_s_allowance_ends_when_a_card_is_laid_again() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = ApduStudio::create_with(
        opts(),
        crate::reader::phone::opener(f.raw_opener(), phones.clone()),
        phones,
    );
    a.settle();
    let phone = crate::demo::PHONE_READER;
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": phone }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    assert!(ap.phone);
    assert_eq!(
        ap.to_whom(),
        format!("to the card on {phone}, a phone linked over the local network")
    );
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);
    let r = agent(&mut a, "send", serde_json::json!({ "command": VERIFY }));
    assert!(!r.error && a.dialogs.is_empty(), "allowed: {}", r.text);
    // The phone is told the person approved both, for the call then for the session; a
    // reading command reads, and nobody approved it (§9.5).
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    let heard: Vec<_> = sim
        .heard()
        .iter()
        .map(|w| (w.name.clone(), w.reads, w.approved))
        .collect();
    assert_eq!(
        heard[heard.len() - 3..],
        [
            ("VERIFY".to_string(), false, true),
            ("VERIFY".to_string(), false, true),
            ("GET CHALLENGE".to_string(), true, false),
        ]
    );

    // The card taken away and laid again (another, maybe, with the same ATR): asked again.
    sim.lay(false);
    sim.lay(true);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// "For the session" holds for the card on the phone when the approval was asked: one laid while
/// it showed (another of the same product, maybe) isn't allowed, and the person is told.
#[test]
fn a_card_laid_while_the_approval_shows_is_not_allowed_for_the_session() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = ApduStudio::create_with(
        opts(),
        crate::reader::phone::opener(f.raw_opener(), phones.clone()),
        phones,
    );
    a.settle();
    let phone = crate::demo::PHONE_READER;
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": phone }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    sim.lay(false);
    sim.lay(true);
    a.agent_answered(ap, true, true);
    let _ = agent_reply(&mut a, &rx);
    let warnings = a.transcript.notes(Level::Warning);
    assert!(
        warnings.iter().any(|w| w
            == &format!(
                "The card on {phone} changed while the approval showed: VERIFY (00 20) isn't \
                 allowed for the session, only this once, on the connection to the card that \
                 was there."
            )),
        "{warnings:?}"
    );
    let infos = a.transcript.notes(Level::Info);
    assert!(
        !infos.iter().any(|m| m.starts_with("Agents may send")),
        "{infos:?}"
    );
    // The card laid: asked.
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": phone }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// An agent's escape command to a phone is refused before the person is asked: the phone could
/// only refuse it.
#[test]
fn an_agent_s_escape_to_a_phone_is_refused_without_asking() {
    let mut a = with_demo_phone();
    let r = agent(
        &mut a,
        "connect",
        serde_json::json!({ "reader": crate::demo::PHONE_READER }),
    );
    assert!(!r.error, "{}", r.text);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "01 02", "to": "reader" }),
    );
    assert!(r.error);
    assert!(
        r.text.contains(
            "ApduStudio didn't send 01 02, a CCID escape command, to Phone Demo (NFC): A phone \
             reader takes no escape commands."
        ),
        "{}",
        r.text
    );
    assert!(a.dialogs.is_empty(), "nothing asked");
}

/// An agent's CCID escape command allowed for the session: every escape command to that reader
/// goes without asking until ApduStudio closes, whatever its bytes, a script's too, and after a
/// change of card, which ends what was allowed for the card. Another reader asks again, and so
/// does a card command. The third button and its tooltip say so, and the risk.
#[test]
fn escape_commands_allowed_for_the_session_are_the_reader_s_until_apdustudio_closes() {
    use serde_json::json;
    const OTHER: &str = "Other Reader 1";
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader(OTHER, &[0x3B, 0x00]);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    for data in [
        &[0x01, 0x02][..],
        &[0x05, 0x06, 0x07],
        &[0x0A, 0x0B],
        &[0x09],
    ] {
        f.answer_control(card::IOCTL_CCID_ESCAPE, data, &[0x00]);
    }
    let sent = |data: &[u8]| {
        f.sent()
            .iter()
            .filter(|s| matches!(s, Sent::Control(_, d) if d == data))
            .count()
    };
    let mut a = connected(&f);
    let r = agent(&mut a, "connect", json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", json!({ "command": "01 02", "to": "reader" }));
    let ap = asked_approval(&mut a);
    let s = ap.for_session().expect("for the session");
    assert_eq!(s.button, "Allow CCID escape commands for the session");
    assert!(s.tip.contains("from any agent"), "{}", s.tip);
    assert!(
        s.tip.contains("a reader of another name asks again"),
        "{}",
        s.tip
    );
    assert!(s.tip.contains("another control code"), "{}", s.tip);
    assert!(s.tip.ends_with(super::agent::ESCAPE_RISK), "{}", s.tip);
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);
    assert_eq!(sent(&[0x01, 0x02]), 1);
    let infos = a.transcript.notes(Level::Info);
    assert!(
        infos.iter().any(|m| m
            == &format!(
                "Agents may send CCID escape commands to {READER} until ApduStudio closes, \
                 whatever card it holds."
            )),
        "{infos:?}"
    );
    // Another escape command, then a script's: they go.
    let r = agent(
        &mut a,
        "send",
        json!({ "command": "05 06 07", "to": "reader" }),
    );
    assert!(!r.error, "{}", r.text);
    let r = agent(
        &mut a,
        "eval",
        json!({ "code": "reader().control('0A 0B').data.length" }),
    );
    assert!(!r.error, "{}", r.text);
    assert!(a.dialogs.is_empty(), "nothing asked");
    assert_eq!((sent(&[0x05, 0x06, 0x07]), sent(&[0x0A, 0x0B])), (1, 1));
    // A command to the reader with a control code of the agent's choice isn't an escape
    // command: it asks each time, from send, eval or a .js script run, and nothing goes while
    // it asks. The approval shows the code and who chose it, with no third button and its own
    // warning.
    let coded = json!({ "command": "0C 0D", "to": "reader", "code": 0x1234_5678 });
    let rx = a.agent_test_call("send", coded);
    let ap = asked_approval(&mut a);
    assert_eq!(sent(&[0x0C, 0x0D]), 0, "nothing goes while it asks");
    assert!(ap.for_session().is_none(), "no third button");
    let kind = "a command to the reader with the control code 0x12345678 (chosen by the agent)";
    assert_eq!(super::agent::command_kind(&ap.commands[0]), kind);
    assert_eq!(
        dialogs::approval_risks(&ap.commands),
        [super::agent::CODE_RISK]
    );
    a.dialogs.push_front(dialogs::Dialog::Agent(ap));
    let shown = draw(&mut a, false, 2);
    assert!(shown.contains(kind), "{shown}");
    assert!(shown.contains(super::agent::CODE_RISK), "{shown}");
    assert!(!shown.contains("for the session"), "{shown}");
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    let r = agent_reply(&mut a, &rx);
    assert!(r.text.contains(&format!("0C 0D, {kind}")), "{}", r.text);
    let refusals = messages(&a);
    assert!(
        refusals
            .last()
            .is_some_and(|m| m.ends_with(&format!("0C 0D, {kind}"))),
        "{refusals:?}"
    );
    let code = "reader().control('0C 0D', 0x12345678)";
    let rx = a.agent_test_call("eval", json!({ "code": code }));
    let ap = asked_approval(&mut a);
    assert_eq!(ap.commands[0].code, Some(0x1234_5678));
    assert!(ap.for_session().is_none(), "no third button");
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
    let p = js_script(
        "agent-control-code",
        r#"
import { reader } from "apdustudio";
export default function () {
  reader().control("0C 0D", 0x12345678);
}
"#,
    );
    let rx = a.agent_test_call("run", json!({ "script": p.to_string_lossy() }));
    let ap = asked_approval(&mut a);
    assert_eq!(sent(&[0x0C, 0x0D]), 0, "nothing goes while it asks");
    assert_eq!(super::agent::command_kind(&ap.commands[0]), kind);
    assert!(ap.for_session().is_none(), "no third button");
    a.agent_answered(ap, false, false);
    agent_reply(&mut a, &rx);
    assert_eq!(sent(&[0x0C, 0x0D]), 0, "nothing sent");
    // A card command asks: allowed for the session, for this card.
    let rx = a.agent_test_call("send", json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);
    // Another reader asks again, with the escape command's warning; Send there holds for that
    // command only: the script's next asks.
    let r = agent(&mut a, "connect", json!({ "reader": OTHER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", json!({ "command": "01 02", "to": "reader" }));
    let ap = asked_approval(&mut a);
    assert_eq!(ap.to.reader, OTHER);
    assert_eq!(
        dialogs::approval_risks(&ap.commands),
        [super::agent::ESCAPE_RISK]
    );
    a.agent_answered(ap, true, false);
    assert!(!agent_reply(&mut a, &rx).error);
    let code = "reader().control('0A 0B')";
    let rx = a.agent_test_call("eval", json!({ "code": code }));
    let ap = asked_approval(&mut a);
    assert_eq!(ap.to.reader, OTHER, "a script's asks too");
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
    assert_eq!(
        (sent(&[0x01, 0x02]), sent(&[0x0A, 0x0B])),
        (2, 1),
        "the one sent, and nothing more"
    );
    // Another card: the person's Run connects to it, which ends what was allowed for the card
    // before, not the reader's escape commands.
    f.set_card(None);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    assert_eq!(a.status, "Run finished: 1 passed, 0 failed.");
    let r = agent(&mut a, "connect", json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let r = agent(&mut a, "send", json!({ "command": "09", "to": "reader" }));
    assert!(!r.error, "{}", r.text);
    assert!(a.dialogs.is_empty(), "nothing asked");
    assert_eq!(sent(&[0x09]), 1);
    let rx = a.agent_test_call("send", json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

// ------------------------------------------------------- cards that come and go, Disconnect

/// The demo's readers and its phone, connected to the phone, with the phone to lift its card.
fn on_the_phone_with_its_card() -> (
    ApduStudio,
    std::sync::Arc<crate::reader::phone::simulated::Simulated>,
) {
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "not connected: {}", a.status);
    (a, sim)
}

/// A card that stayed on the phone while its link was down (listening turned off and on) wasn't
/// told when the phone linked again, where another relink told it. The link's end took the
/// reader, and its card, from the PC (phone link §8.1): with no connection waiting for it, the
/// card is told removed as the reader goes, and put in as it comes back, as in a reader plugged
/// in again. A waiting connection that goes on with the card tells neither (the test below);
/// one that comes back to another activation tells the card put in.
#[test]
fn a_card_on_a_phone_that_links_again_is_told_put_in() {
    let notes = |a: &ApduStudio, what: &str| {
        a.transcript
            .notes(Level::Info)
            .iter()
            .filter(|n| n.starts_with(what))
            .count()
    };
    let inserted = format!("Card inserted in {}", crate::demo::PHONE_READER);
    let removed = format!("Card removed from {}", crate::demo::PHONE_READER);

    // No connection: the phone's reader chosen, its card on it all along.
    let phones = crate::reader::phone::Phones::default();
    let sim = std::sync::Arc::new(crate::demo::phone());
    phones.add_simulated(crate::demo::PHONE, sim.clone());
    let opener = crate::reader::phone::opener(crate::demo::system().raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones);
    a.settle();
    a.choose_reader(2);
    look(&mut a);
    look(&mut a);
    assert_eq!(notes(&a, &inserted), 0, "nothing changed yet");
    sim.stop("The person at the phone stopped the link.");
    look(&mut a);
    look(&mut a);
    assert_eq!(
        notes(&a, &removed),
        1,
        "the reader went, and its card with it: {:?}",
        a.transcript.notes(Level::Info)
    );
    sim.link_again();
    look(&mut a);
    look(&mut a);
    // Removed, then put in: each once, in that order.
    let cards: Vec<String> = a
        .transcript
        .notes(Level::Info)
        .into_iter()
        .filter(|n| n.starts_with(&inserted) || n.starts_with(&removed))
        .map(|n| n.lines().next().unwrap_or_default().to_string())
        .collect();
    assert_eq!(cards, [removed.clone(), inserted.clone()]);

    // A connection waits, and the phone comes back with its card activated again: the
    // connection is lost, the card told put in, and Reconnect offered.
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    sim.stop("The person at the phone stopped the link.");
    look(&mut a);
    sim.lay(false);
    sim.lay(true);
    sim.link_again();
    look(&mut a);
    look(&mut a);
    assert!(a.card_open && a.card_removed, "{}", a.status);
    assert_eq!(
        notes(&a, &inserted),
        1,
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    assert_eq!(
        notes(&a, &removed),
        0,
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    assert!(
        a.seen.as_ref().is_some_and(|(_, present, _)| *present),
        "Reconnect is offered"
    );
    assert_eq!(
        a.status,
        format!(
            "A card is in {} again: Reconnect to use it.",
            crate::demo::PHONE_READER
        )
    );
}

/// The top line said "Connected" long after the card had left the phone and its link had ended
/// and come back. A card taken away loses the connection, as the top line now says; a link that
/// ends leaves the connection waiting, which goes on when the phone is back with the same card,
/// and is lost when it comes back without it (phone link §8.2). Each is told once.
#[test]
fn the_top_line_tells_a_connection_lost_or_waiting_for_its_phone() {
    let words = |a: &ApduStudio| a.connection_words(a.card_info.as_ref().expect("connected"));
    let told = |a: &ApduStudio, what: &str| {
        let notes = a.transcript.notes(Level::Info);
        notes.iter().filter(|n| n.contains(what)).count()
    };
    // The card taken away: lost, and Reconnect.
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    assert_eq!(words(&a), ("Connected · Shared · T1".to_string(), None));
    sim.lay(false);
    look(&mut a);
    assert!(a.card_open && a.card_removed, "{}", a.status);
    let (state, why) = words(&a);
    assert_eq!(state, "Connection lost · the card is gone");
    assert!(why.is_some_and(|w| w.contains("Reconnect")));
    draw(&mut a, false, 2);

    // The link ends, and the phone comes back with the same card: the connection goes on.
    let (mut a, sim) = on_the_phone_with_its_card();
    let name = a.reader_name();
    look(&mut a);
    sim.stop("The person at the phone stopped the link.");
    look(&mut a);
    look(&mut a);
    assert!(a.card_open && !a.card_removed, "{}", a.status);
    let (state, why) = words(&a);
    assert_eq!(state, "Waiting for the phone · Shared · T1");
    assert_eq!(
        why.as_deref(),
        Some(
            "The person at the phone stopped the link. The connection goes on only if the phone \
             comes back with the card still activated, else Reconnect; commands fail until then."
        )
    );
    assert_eq!(
        told(&a, &format!("The connection to {name} waits: ")),
        1,
        "told once: {:?}",
        a.transcript.notes(Level::Info)
    );
    draw(&mut a, true, 2);
    sim.link_again();
    look(&mut a);
    look(&mut a);
    assert_eq!(words(&a), ("Connected · Shared · T1".to_string(), None));
    assert_eq!(
        last_note(&a),
        format!("{name} is back with the same card: the connection goes on.")
    );
    assert_eq!(
        told(&a, "Card removed"),
        0,
        "{:?}",
        a.transcript.notes(Level::Info)
    );
    // The connection's commands go to the card again.
    a.scenario = scenario::parse("apdustudio-script 1\ncard: 00 A4 04 00 06 F0 41 50 44 55 01\n")
        .expect("a script");
    a.reset_row_results();
    run_to_end(&mut a);
    assert!(a.card_open && !a.card_removed, "{}", a.status);
    assert!(a.status.contains("1 passed"), "{}", a.status);
    assert_eq!(
        told(&a, "Card removed"),
        0,
        "{:?}",
        a.transcript.notes(Level::Info)
    );

    // The link ends, and the phone comes back without the card: lost.
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    sim.stop("The person at the phone stopped the link.");
    look(&mut a);
    sim.lay(false);
    sim.link_again();
    look(&mut a);
    look(&mut a);
    assert!(a.card_open && a.card_removed, "{}", a.status);
    assert_eq!(words(&a).0, "Connection lost · the card is gone");
    assert_eq!(
        last_note(&a),
        format!(
            "{name} is back, but not with the connection's card (taken away, or activated \
             again): the connection is lost."
        )
    );
    assert_eq!(
        told(&a, "Card removed"),
        0,
        "told once: {:?}",
        a.transcript.notes(Level::Info)
    );
}

/// The fake reader and two paired phones, Pixel 6 (fingerprint 07...) and Pixel 7 (fingerprint
/// 08...), listed and not linked; the phones' registry, to link them.
fn with_two_paired_phones() -> (ApduStudio, crate::reader::phone::Phones) {
    use crate::reader::phone::pairing::Paired;
    use crate::reader::phone::tls::Fingerprint;
    let paired = |device: &str, b: u8| Paired {
        device: device.into(),
        fingerprint: Fingerprint([b; 32]),
        paired: "2026-12-01".into(),
        last_linked: String::new(),
    };
    let f = FakeSystem::with_card(READER, &ATR);
    let phones = crate::reader::phone::Phones::default();
    let opener = crate::reader::phone::opener(f.raw_opener(), phones.clone());
    let mut a = ApduStudio::create_with(opts(), opener, phones.clone());
    a.settle();
    phones.set_paired(&[paired("Pixel 6", 7), paired("Pixel 7", 8)]);
    phones.set_listening(true);
    a.refresh_readers();
    a.settle();
    (a, phones)
}

/// A phone just paired linked, and the readers kept chosen the paired phone that wasn't linked.
/// A phone that links takes the place of a chosen reader that isn't there, not of one that is;
/// the log keeps the change.
#[test]
fn a_phone_that_links_is_chosen_in_place_of_one_that_isn_t_there() {
    use crate::reader::phone::link::PhoneLink;
    use crate::reader::phone::tls::Fingerprint;
    use std::sync::Arc;
    let (six, seven) = (Fingerprint([7; 32]), Fingerprint([8; 32]));
    let (mut a, phones) = with_two_paired_phones();
    let at = |a: &ApduStudio, name: &str| a.readers.iter().position(|r| r == name).unwrap();
    a.choose_reader(at(&a, "Phone Pixel 6 (NFC)"));
    let logp = std::env::temp_dir().join(format!("apdu-studio-chosen-{}.log", std::process::id()));
    a.log = Some(Journal::create(&logp).expect("log"));

    // Pixel 7 links: chosen, as Pixel 6 isn't linked.
    let link7: Arc<dyn PhoneLink> = Arc::new(crate::demo::phone());
    assert!(phones.linked(&seven, link7.clone()));
    a.refresh_readers();
    a.settle();
    assert_eq!(a.reader_name(), "Phone Pixel 7 (NFC)");
    assert_eq!(
        a.status,
        "Phone Pixel 7 (NFC) linked: it is the reader chosen now, as Phone Pixel 6 (NFC) isn't \
         linked."
    );
    a.log = None;
    let log = std::fs::read_to_string(&logp).unwrap();
    let _ = std::fs::remove_file(&logp);
    assert!(
        log.contains("Reader: Phone Pixel 7 (NFC), chosen as it linked"),
        "{log}"
    );

    // Pixel 6 links: the reader chosen is there, and stays chosen.
    let link6: Arc<dyn PhoneLink> = Arc::new(crate::demo::phone());
    assert!(phones.linked(&six, link6.clone()));
    a.refresh_readers();
    a.settle();
    assert_eq!(a.reader_name(), "Phone Pixel 7 (NFC)");

    // The card reader chosen, Pixel 6 links again: the card reader stays chosen.
    phones.gone(&six, &link6);
    a.refresh_readers();
    a.settle();
    a.choose_reader(at(&a, READER));
    assert!(phones.linked(&six, link6));
    a.refresh_readers();
    a.settle();
    assert_eq!(a.reader_name(), READER);
}

/// A phone that links leaves the choice as it is while a connection to the chosen phone goes
/// on, or Connect waits for a card in it, that phone's link ended meanwhile: the chosen reader
/// isn't there, but it is in use.
#[test]
fn a_phone_that_links_leaves_a_connection_to_the_chosen_one_as_it_is() {
    use crate::reader::phone::link::PhoneLink;
    use crate::reader::phone::tls::Fingerprint;
    use std::sync::Arc;
    let (six, seven) = (Fingerprint([7; 32]), Fingerprint([8; 32]));
    let pixel6 = "Phone Pixel 6 (NFC)";
    let at = |a: &ApduStudio, name: &str| a.readers.iter().position(|r| r == name).unwrap();
    let link_again = |a: &mut ApduStudio, phones: &crate::reader::phone::Phones| {
        let link7: Arc<dyn PhoneLink> = Arc::new(crate::demo::phone());
        assert!(phones.linked(&seven, link7));
        a.refresh_readers();
        a.settle();
    };

    // A connection to Pixel 6, which waits for it once its link ends.
    let (mut a, phones) = with_two_paired_phones();
    let link6: Arc<dyn PhoneLink> = Arc::new(crate::demo::phone());
    assert!(phones.linked(&six, link6.clone()));
    a.refresh_readers();
    a.settle();
    a.choose_reader(at(&a, pixel6));
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.card_open, "{}", a.status);
    look(&mut a);
    phones.gone(&six, &link6);
    a.refresh_readers();
    a.settle();
    look(&mut a);
    assert!(
        a.card_open && a.phone_away.is_some(),
        "it waits: {}",
        a.status
    );
    link_again(&mut a, &phones);
    assert_eq!(a.reader_name(), pixel6);
    assert!(a.card_open && a.phone_away.is_some(), "{}", a.status);

    // Connect waits for a card in Pixel 6, whose link then ends.
    let (mut a, phones) = with_two_paired_phones();
    let sim6 = Arc::new(crate::demo::phone());
    sim6.lay(false);
    let link6: Arc<dyn PhoneLink> = sim6.clone();
    assert!(phones.linked(&six, link6.clone()));
    a.refresh_readers();
    a.settle();
    a.choose_reader(at(&a, pixel6));
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.waiting.is_some(), "{}", a.status);
    phones.gone(&six, &link6);
    a.refresh_readers();
    a.settle();
    look(&mut a);
    assert!(a.waiting.is_some(), "{}", a.status);
    link_again(&mut a, &phones);
    assert_eq!(a.reader_name(), pixel6);
    assert!(a.waiting.is_some(), "{}", a.status);
}

/// A narrow case of an app that leaves the screen: the phone's link drops and comes back with
/// the same card between a look's read of the reader and its check of the connection. The
/// reader reads not there, the connection's card is there: nothing is told, and the connection
/// goes on.
#[test]
fn a_link_back_between_a_look_s_two_reads_tells_nothing() {
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    let before = a.transcript.notes(Level::Info).len();
    sim.missing_once();
    look(&mut a);
    look(&mut a);
    assert!(
        a.card_open && !a.card_removed && a.phone_away.is_none(),
        "{}",
        a.status
    );
    let words = a.connection_words(a.card_info.as_ref().expect("connected"));
    assert_eq!(words, ("Connected · Shared · T1".to_string(), None));
    let notes = a.transcript.notes(Level::Info);
    let cards: Vec<&String> = notes[before..]
        .iter()
        .filter(|n| n.starts_with("Card removed") || n.starts_with("Card inserted"))
        .collect();
    assert!(cards.is_empty(), "{cards:?}");
    // Its commands go to the card.
    a.scenario = scenario::parse("apdustudio-script 1\ncard: 00 A4 04 00 06 F0 41 50 44 55 01\n")
        .expect("a script");
    a.reset_row_results();
    run_to_end(&mut a);
    assert!(a.status.contains("1 passed"), "{}", a.status);
}

/// A look whose read of the reader finds the phone not there, while its check of the connection
/// finds the card activated again (ResetCard: the phone reset it, phone link §8.2), tells the
/// card removed and the connection lost, as for a card taken away.
#[test]
fn a_card_activated_again_between_a_look_s_two_reads_is_told_removed() {
    use crate::reader::phone::link::PhoneLink;
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    let bound = sim.view().card.expect("a card").number;
    sim.reset(bound, std::time::Duration::ZERO)
        .expect("activated again");
    sim.missing_once();
    look(&mut a);
    assert!(a.card_open && a.card_removed, "{}", a.status);
    assert_eq!(
        a.status,
        "The card was removed: the connection is lost. Reconnect once a card is back."
    );
    let removed = format!("Card removed from {}", crate::demo::PHONE_READER);
    assert!(
        a.transcript.notes(Level::Info).contains(&removed),
        "{:?}",
        a.transcript.notes(Level::Info)
    );
}

/// The phone's app left the screen and came back, its link up and the card on it. Leaving the
/// screen ends the card's activation (`card` `out`, then `reader` `away`, phone link §8.2): the
/// window told neither the card removed nor the connection lost, then the card put in, and the
/// top line said "Connected" until a command failed. The card is told removed as the reader
/// goes, the connection lost, and the card put in as it comes back, with Reconnect; with no
/// connection, the same pair of notes.
#[test]
fn a_card_is_told_removed_when_the_phone_s_app_leaves_the_screen() {
    let cards = |a: &ApduStudio| -> Vec<String> {
        a.transcript
            .notes(Level::Info)
            .into_iter()
            .filter(|n| n.starts_with("Card inserted") || n.starts_with("Card removed"))
            .map(|n| n.lines().next().unwrap_or_default().to_string())
            .collect()
    };
    let name = crate::demo::PHONE_READER;
    let pair = [
        format!("Card removed from {name}"),
        format!("Card inserted in {name}"),
    ];

    // A connection open: lost as the app leaves the screen.
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    sim.away(true);
    look(&mut a);
    look(&mut a);
    assert!(a.card_open && a.card_removed, "{}", a.status);
    let words = a.connection_words(a.card_info.as_ref().expect("connected"));
    assert_eq!(words.0, "Connection lost · the card is gone");
    assert_eq!(
        a.status,
        "The card was removed: the connection is lost. Reconnect once a card is back."
    );
    sim.away(false);
    look(&mut a);
    look(&mut a);
    assert_eq!(cards(&a), pair, "{:?}", a.transcript.notes(Level::Info));
    assert_eq!(
        a.status,
        format!("A card is in {name} again: Reconnect to use it.")
    );
    a.do_reconnect();
    a.settle();
    assert!(a.card_open && !a.card_removed, "{}", a.status);

    // No connection: the same pair.
    let (mut a, sim) = on_the_phone_with_its_card();
    a.do_disconnect(Disp::Leave);
    a.settle();
    look(&mut a);
    sim.away(true);
    look(&mut a);
    sim.away(false);
    look(&mut a);
    look(&mut a);
    assert_eq!(cards(&a), pair, "{:?}", a.transcript.notes(Level::Info));
}

/// The person sat in a run's form, the card left the phone and came back, and the window said
/// nothing until the run's command failed. It tells both as they happen now, and the run's
/// command then finds the connection lost.
#[test]
fn a_card_that_leaves_the_phone_while_a_run_s_form_is_open_is_told_at_once() {
    let (mut a, sim) = on_the_phone_with_its_card();
    look(&mut a);
    let p = js_script(
        "form",
        r#"
import { reader } from "apdustudio";
export const params = { code: { label: "Code", type: "text", default: "" } };
export default function () { reader().send("00A4040006F04150445501").expect("90 00"); }
"#,
    );
    a.open_path(p);
    a.start_js_run();
    a.settle();
    let mut form = None;
    for _ in 0..2000 {
        a.step_js(false);
        a.settle();
        if let Some(Dialog::Form { .. }) = a.dialogs.front() {
            form = a.dialogs.pop_front();
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let Some(Dialog::Form {
        fields,
        texts,
        reply,
        ..
    }) = form
    else {
        panic!("the run asked no parameters: {}", a.status);
    };
    assert!(a.running);
    // The card leaves the phone while the form waits on the person, then comes back.
    sim.lay(false);
    look(&mut a);
    let phone = crate::demo::PHONE_READER;
    assert_eq!(last_note(&a), format!("Card removed from {phone}"));
    assert!(a.card_removed, "the connection is lost");
    sim.lay(true);
    look(&mut a);
    assert!(
        last_note(&a).starts_with(&format!("Card inserted in {phone}")),
        "{}",
        last_note(&a)
    );
    assert!(a.status.contains("Reconnect"), "{}", a.status);
    // Confirmed: the run's command finds the card gone, as the window said.
    a.form_answered(fields, texts, reply, true);
    for _ in 0..2000 {
        if !a.running {
            break;
        }
        a.step_js(false);
        a.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(a.status.starts_with("Run stopped"), "{}", a.status);
    assert!(
        messages(&a)
            .iter()
            .any(|m| m.contains("SCARD_W_REMOVED_CARD")),
        "{:?}",
        messages(&a)
    );
}

/// The run's entries since it started: an exchange by its answer's status word or its error, a
/// note by its text.
fn since_the_run(a: &ApduStudio) -> Vec<String> {
    a.transcript
        .entries()
        .map(|e| match &e.body {
            Body::Exchange { reply: Ok(r), .. } => {
                format!("answer {}", scenario::hex_spaced(&r[r.len() - 2..]))
            }
            Body::Exchange { reply: Err(e), .. } => format!("error {e}"),
            Body::Note { text, .. } => text.clone(),
        })
        .skip_while(|t| !t.starts_with("Run: "))
        .collect()
}

/// The commands of the run that were answered.
fn answered(a: &ApduStudio) -> usize {
    since_the_run(a)
        .iter()
        .filter(|t| t.starts_with("answer "))
        .count()
}

/// The demo's AID selected: the command the runs below send.
const SELECT_DEMO: [u8; 11] = [
    0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
];

/// The card's leaving is told once, after the last command answered and before the one that
/// failed (an iteration's end may come between): returns where that one is.
fn told_before_the_failure(a: &ApduStudio) -> usize {
    let run = since_the_run(a);
    let removed = format!("Card removed from {}", a.reader_name());
    let at = run.iter().position(|t| *t == removed);
    let failed = run.iter().position(|t| t.starts_with("error "));
    let (Some(at), Some(failed)) = (at, failed) else {
        panic!("not told, or nothing failed: {run:?}");
    };
    assert!(at < failed, "{run:?}");
    assert!(
        !run[at..failed].iter().any(|t| t.starts_with("answer ")),
        "{run:?}"
    );
    assert_eq!(run.iter().filter(|t| **t == removed).count(), 1, "{run:?}");
    assert!(run[failed].contains("(SCARD_W_REMOVED_CARD"), "{run:?}");
    failed
}

/// A `.apdu` run of 300 iterations on `a`'s connection, whose card `take_away` takes away
/// after three: the run stops at the command that finds it gone, and tells its leaving before.
fn a_run_whose_card_leaves(mut a: ApduStudio, take_away: &dyn Fn()) {
    a.scenario = scenario::parse(&format!(
        "apdustudio-script 1\ncard: {}\n",
        scenario::hex_spaced(&SELECT_DEMO)
    ))
    .expect("a script");
    a.reset_row_results();
    a.repeat_count = "300".into();
    a.start_run();
    a.settle();
    while answered(&a) < 3 {
        assert!(a.running, "{}", a.status);
        a.step_run(false);
        a.settle();
    }
    take_away();
    // A look is due.
    a.last_presence_check = None;
    for _ in 0..10 {
        if !a.running {
            break;
        }
        a.step_run(false);
        a.settle();
    }
    assert!(!a.running, "the run went on: {}", a.status);
    assert_eq!(
        a.status,
        "Run stopped, its connection lost: 3 passed, 1 failed. Reconnect, then Run again."
    );
    let run = since_the_run(&a);
    let closing = &run[told_before_the_failure(&a) + 1..];
    assert_eq!(closing.len(), 1, "{run:?}");
    assert!(
        closing[0].starts_with(
            "Stopped: the connection to the card was lost (SCARD_W_REMOVED_CARD), and each \
             command that follows would fail at once. Connect again, then run the script \
             again.\nResult: 4 commands, 3 passed, 1 failed"
        ),
        "{}",
        closing[0]
    );
    let words = a.connection_words(a.card_info.as_ref().expect("held"));
    assert_eq!(words.0, "Connection lost · the card is gone");
}

/// A JavaScript run of 300 iterations on `a`'s connection, whose card `take_away` takes away
/// after three: told before the command that fails, which ends the run (`ExchangeError`).
/// `name`: the script's folder, one per test, as tests run at once.
fn a_javascript_run_whose_card_leaves(mut a: ApduStudio, name: &str, take_away: &dyn Fn()) {
    let p = js_script(
        name,
        r#"
import { reader } from "apdustudio";
export default function () { reader().send("00A4040006F04150445501"); }
"#,
    );
    a.open_path(p);
    a.repeat_count = "300".into();
    a.start_js_run();
    a.settle();
    let mut taken = false;
    for _ in 0..4000 {
        if !a.running {
            break;
        }
        if !taken && answered(&a) >= 3 {
            take_away();
            a.last_presence_check = None;
            taken = true;
        }
        a.step_js(false);
        a.settle();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(taken && !a.running, "{}", a.status);
    assert!(
        a.status.starts_with("Run stopped: ExchangeError"),
        "{}",
        a.status
    );
    told_before_the_failure(&a);
    let run = since_the_run(&a);
    let errors = run.iter().filter(|t| t.starts_with("error ")).count();
    assert_eq!(errors, 1, "{run:?}");
}

/// With a phone, the card taken away at the 83rd of 300 iterations, the run went on, each of
/// its 435 commands left failing at once with SCARD_W_REMOVED_CARD, and the exchanges told
/// nothing of the card's leaving among the run's. 1.4.0 did the same with a PC/SC reader. A run
/// looks at the reader between its commands now, so the leaving is told where it happened, and
/// stops at the first command that finds the connection lost, saying to Reconnect; a JavaScript
/// run looks before its commands too.
#[test]
fn a_run_stops_where_its_card_leaves_and_tells_it_there() {
    for js in [false, true] {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&SELECT_DEMO, &[0x90, 0x00]);
        let a = connected(&f);
        let take_away = || f.set_card(None);
        if js {
            a_javascript_run_whose_card_leaves(a, "leaves-pcsc", &take_away);
        } else {
            a_run_whose_card_leaves(a, &take_away);
        }
    }
}

/// The same with a phone: the card taken away from it. The look asks the phone's connection
/// too, which finds its card gone (phone link §8.2): told once.
#[test]
fn a_run_on_a_phone_stops_where_its_card_leaves_and_tells_it_there() {
    let (a, sim) = on_the_phone_with_its_card();
    a_run_whose_card_leaves(a, &|| sim.lay(false));
    let (a, sim) = on_the_phone_with_its_card();
    a_javascript_run_whose_card_leaves(a, "leaves-phone", &|| sim.lay(false));
}

// ------------------------------------------------------------ Run connects again

/// Every entry of the exchanges, as `since_the_run` gives them.
fn all_entries(a: &ApduStudio) -> Vec<String> {
    a.transcript
        .entries()
        .map(|e| match &e.body {
            Body::Exchange { reply: Ok(r), .. } => {
                format!("answer {}", scenario::hex_spaced(&r[r.len() - 2..]))
            }
            Body::Exchange { reply: Err(e), .. } => format!("error {e}"),
            Body::Note { text, .. } => text.clone(),
        })
        .collect()
}

/// The `.apdu` script of one SELECT of the demo's AID, run `times` times.
fn select_demo_script(a: &mut ApduStudio, times: u32) {
    a.scenario = scenario::parse(&format!(
        "apdustudio-script 1\ncard: {}\n",
        scenario::hex_spaced(&SELECT_DEMO)
    ))
    .expect("a script");
    a.reset_row_results();
    a.repeat_count = times.to_string();
}

/// What Run says when it connected again to `reader`, to `which` card.
fn connected_again(reader: &str, which: &str) -> String {
    format!(
        "The connection to {reader} was lost (its card taken out, changed or activated again): \
         Run connected again, the same way, before its first command, to {which}."
    )
}

/// Since the entry `from`: Run's word that it connected again, then the connection's note
/// with the card's ATR, then the run's first line, and the run's command answered.
fn run_connected_again_first(a: &ApduStudio, from: usize, reader: &str, which: &str, atr: &[u8]) {
    let e = &all_entries(a)[from..];
    assert_eq!(e[0], connected_again(reader, which), "{e:?}");
    assert!(
        e[1].starts_with(&format!("Connected to {reader} (Shared"))
            && e[1].ends_with(&format!("\nATR {}", super::transcript::hex(atr))),
        "{e:?}"
    );
    assert!(e[2].starts_with("Run: "), "{e:?}");
    assert!(e.contains(&"answer 90 00".to_string()), "{e:?}");
    assert!(a.card_open && !a.card_removed);
    assert_eq!(a.card_info.as_ref().map(|c| c.atr.as_slice()), Some(atr));
}

/// The connection's card taken out and put back since (or activated again on a phone): Run
/// connects again, the same way, says so before the run's first line, with the card's ATR, and
/// runs. Whether a look told it first or not: the reader thread knows, when the window may not
/// have looked yet.
#[test]
fn run_connects_again_to_the_card_put_back() {
    for told in [false, true] {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&SELECT_DEMO, &[0x90, 0x00]);
        let mut a = connected(&f);
        // The window's look between: it counts the reader's events from there.
        look(&mut a);
        f.set_card(None);
        f.set_card(Some(FakeCard {
            atr: ATR.to_vec(),
            protocol: Protocol::T1,
        }));
        if told {
            look(&mut a);
            assert!(a.card_removed, "told");
        }
        let from = a.transcript.len();
        select_demo_script(&mut a, 1);
        run_to_end(&mut a);
        run_connected_again_first(&a, from, READER, "a card with the same ATR as before", &ATR);
        assert_eq!(a.status, "Run finished: 1 passed, 0 failed.");
        assert_eq!(transmits(&f), 1);
    }

    // On a phone, the card laid again: activated again (§8.2).
    let (mut a, sim) = on_the_phone_with_its_card();
    let atr = a.card_info.as_ref().expect("connected").atr.clone();
    sim.lay(false);
    sim.lay(true);
    let from = a.transcript.len();
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    let phone = crate::demo::PHONE_READER;
    run_connected_again_first(&a, from, phone, "a card with the same ATR as before", &atr);
}

/// Another card in the reader: Run says it is another, and a JavaScript run's reader() gives
/// its ATR, where it gave the card's before.
#[test]
fn run_connects_again_to_another_card_and_says_so() {
    const OTHER: [u8; 4] = [0x3B, 0x02, 0x14, 0x51];
    for js in [false, true] {
        let f = FakeSystem::with_card(READER, &ATR);
        f.answer(&SELECT_DEMO, &[0x90, 0x00]);
        let mut a = connected(&f);
        f.set_card(Some(FakeCard {
            atr: OTHER.to_vec(),
            protocol: Protocol::T1,
        }));
        let mut from = a.transcript.len();
        if js {
            let p = js_script(
                "another-card",
                r#"
import { reader, hex } from "apdustudio";
export default function () {
  console.log(`ATR ${hex(reader().atr)}`);
  reader().send("00A4040006F04150445501");
}
"#,
            );
            a.open_path(p);
            from = a.transcript.len();
            run_js_to_end(&mut a, &|_| None);
            let e = all_entries(&a);
            let said = format!("ATR {}", scenario::hex_spaced(&OTHER));
            let run = e.iter().position(|t| t.starts_with("Run: "));
            let printed = e.iter().rposition(|t| *t == said);
            assert!(
                run.zip(printed).is_some_and(|(r, p)| r < p),
                "reader() gives the card there: {e:?}"
            );
        } else {
            select_demo_script(&mut a, 1);
            run_to_end(&mut a);
        }
        run_connected_again_first(
            &a,
            from,
            READER,
            "another card: its ATR isn't the one before",
            &OTHER,
        );
    }
}

/// On a phone, a JavaScript run's reader().contactless gives what the phone told of the
/// connection's card, nothing sent for it. Once another card is laid, Run connects again, and it
/// gives the new card's, as reader().atr gives its ATR.
#[test]
fn reader_contactless_gives_the_connection_s_card_then_the_one_run_connected_to() {
    use crate::reader::phone::simulated::TypeA;
    let (mut a, sim) = on_the_phone_with_its_card();
    let p = js_script(
        "contactless",
        r#"
import { reader, hex } from "apdustudio";
export default function () {
  const c = reader().contactless;
  console.log(`${c.tech}, storage ${c.storage}, UID ${hex(c.uid)}, SAK ${c.sak}`);
  reader().send("00A4040006F04150445501");
}
"#,
    );
    a.open_path(p);
    let from = a.transcript.len();
    let heard = sim.heard().len();
    run_js_to_end(&mut a, &|_| None);
    let e = all_entries(&a);
    let said = |uid: &str| format!("NFC-A, storage false, UID {uid}, SAK 32");
    assert!(e[from..].contains(&said("08 A1 23 45")), "{e:?}");
    // The SELECT only: nothing was sent for the facts, nothing asked.
    let names: Vec<String> = sim.heard()[heard..]
        .iter()
        .map(|w| w.name.clone())
        .collect();
    assert_eq!(names, ["SELECT"]);
    assert!(a.dialogs.is_empty());

    let atr = a.card_info.as_ref().expect("connected").atr.clone();
    sim.lay_another(TypeA {
        uid: vec![0x08, 0x67, 0x89, 0xAB],
        historical: crate::demo::PHONE_HISTORICAL.to_vec(),
    });
    let from = a.transcript.len();
    run_js_to_end(&mut a, &|_| None);
    let phone = crate::demo::PHONE_READER;
    run_connected_again_first(&a, from, phone, "a card with the same ATR as before", &atr);
    let e = all_entries(&a);
    assert!(e[from..].contains(&said("08 67 89 AB")), "{e:?}");
}

/// In the window, a script's reconnect() reads the card it connects to: laid on the phone
/// meanwhile, its UID is the new card's.
#[test]
fn a_script_s_reconnect_in_the_window_reads_the_new_card_s_facts() {
    use crate::reader::phone::simulated::TypeA;
    let (mut a, sim) = on_the_phone_with_its_card();
    let p = js_script(
        "contactless-reconnect",
        r#"
import { reader, hex } from "apdustudio";
import { prompt } from "apdustudio/ui";
export default function () {
  console.log(`first ${hex(reader().contactless.uid)}`);
  prompt("Lay another card", { name: "next" });
  reader().reconnect({ disposition: "leave" });
  console.log(`then ${hex(reader().contactless.uid)}`);
}
"#,
    );
    a.open_path(p);
    let from = a.transcript.len();
    run_js_to_end(&mut a, &|_| {
        sim.lay_another(TypeA {
            uid: vec![0x08, 0x67, 0x89, 0xAB],
            historical: crate::demo::PHONE_HISTORICAL.to_vec(),
        });
        Some("yes".into())
    });
    let e = all_entries(&a);
    assert!(
        e[from..].contains(&"first 08 A1 23 45".to_string()),
        "{e:?}"
    );
    assert!(e[from..].contains(&"then 08 67 89 AB".to_string()), "{e:?}");
    let kept = a.card_info.as_ref().and_then(|c| c.contactless.clone());
    assert_eq!(
        kept.map(|c| c.facts.tag.uid),
        Some(vec![0x08, 0x67, 0x89, 0xAB])
    );
}

/// No card in the reader: the run doesn't start, and says to put one in (lay one on a phone);
/// it doesn't wait for one.
#[test]
fn run_without_a_card_does_not_start_and_says_to_put_one_in() {
    let (mut a, sim) = on_the_phone_with_its_card();
    sim.lay(false);
    select_demo_script(&mut a, 1);
    a.start_run();
    a.settle();
    let phone = crate::demo::PHONE_READER;
    assert_eq!(
        a.status,
        format!(
            "No card in {phone}: the connection's card is gone, and the run didn't start. Lay a \
             card on the phone, then Run again."
        )
    );
    assert!(!a.running && a.run.is_none() && a.waiting.is_none());
    assert!(a.card_removed, "Reconnect is offered");
    assert!(
        !all_entries(&a).iter().any(|t| t.starts_with("Run: ")),
        "no run"
    );
    // A JavaScript run neither.
    let p = js_script(
        "no-card",
        r#"
import { reader } from "apdustudio";
export default function () { reader().send("00A4040006F04150445501"); }
"#,
    );
    a.open_path(p);
    a.start_js_run();
    a.settle();
    assert!(
        a.status.starts_with(&format!("No card in {phone}")),
        "{}",
        a.status
    );
    assert!(!a.running && a.js_run.is_none());
}

/// Run connects again before its first command only: a card taken out and put back during a
/// run of several iterations stops it, as before, and the run connects to nothing.
#[test]
fn a_card_put_back_during_a_run_stops_it_all_the_same() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = connected(&f);
    select_demo_script(&mut a, 3);
    a.start_run();
    a.settle();
    while answered(&a) < 1 {
        assert!(a.running, "{}", a.status);
        a.step_run(false);
        a.settle();
    }
    f.set_card(None);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    for _ in 0..10 {
        if !a.running {
            break;
        }
        a.step_run(false);
        a.settle();
    }
    assert!(!a.running, "{}", a.status);
    assert_eq!(
        a.status,
        "Run stopped, its connection lost: 1 passed, 1 failed. Reconnect, then Run again."
    );
    assert_eq!(transmits(&f), 1);
    let e = all_entries(&a);
    assert!(
        !e.iter().any(|t| t.contains("Run connected again")),
        "{e:?}"
    );
}

/// A command sent alone (Send, Step) may count on what the card held (an application
/// selected, a sector authenticated): it keeps the error and Reconnect, and connects to
/// nothing.
#[test]
fn send_and_step_do_not_connect_again() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = connected(&f);
    f.set_card(None);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    a.command_text = scenario::hex_spaced(&SELECT_DEMO);
    a.do_transmit();
    a.settle();
    assert!(a.status.contains("SCARD_W_REMOVED_CARD"), "{}", a.status);
    select_demo_script(&mut a, 1);
    a.step_selected();
    a.settle();
    assert!(a.status.contains("SCARD_W_REMOVED_CARD"), "{}", a.status);
    assert_eq!(transmits(&f), 0);
    assert!(
        !all_entries(&a)
            .iter()
            .any(|t| t.contains("Run connected again")),
        "connected again"
    );
}

/// An agent's command on the lost connection keeps its error, as before: nothing connects
/// again for an agent. What the person allowed it for the session ends when Run connects
/// again to the card there, as when a look finds the card taken out: a card of the same ATR
/// may be another.
#[test]
fn an_agent_does_not_connect_again_and_its_allowance_ends_with_run_s() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = connected(&f);
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);
    let sent = transmits(&f);

    f.set_card(None);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": scenario::hex_spaced(&SELECT_DEMO) }),
    );
    assert!(
        r.error && r.text.contains("SCARD_W_REMOVED_CARD"),
        "{}",
        r.text
    );
    assert_eq!(transmits(&f), sent, "nothing connected again");

    // The person's Run connects again: the agent's VERIFY asks again.
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    assert_eq!(a.status, "Run finished: 1 passed, 0 failed.");
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// Another card, and a script whose atr: line was written for the card before: Run connects
/// again, then checks that card's ATR, not the one before, and refuses the run; nothing is
/// sent.
#[test]
fn run_checks_the_atr_line_against_the_card_it_connected_again_to() {
    const OTHER: [u8; 4] = [0x3B, 0x02, 0x14, 0x51];
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = connected(&f);
    f.set_card(Some(FakeCard {
        atr: OTHER.to_vec(),
        protocol: Protocol::T1,
    }));
    a.scenario = scenario::parse(&format!(
        "apdustudio-script 1\natr: {}\ncard: {}\n",
        scenario::hex_spaced(&ATR),
        scenario::hex_spaced(&SELECT_DEMO)
    ))
    .expect("a script");
    a.reset_row_results();
    let from = a.transcript.len();
    a.start_run();
    a.settle();
    let e = &all_entries(&a)[from..];
    assert_eq!(
        e[0],
        connected_again(READER, "another card: its ATR isn't the one before"),
        "{e:?}"
    );
    assert!(
        a.status
            .starts_with("This card's ATR isn't the one the script expects"),
        "{}",
        a.status
    );
    assert!(!a.running && a.run.is_none());
    assert_eq!(transmits(&f), 0);
}

/// A card reset by another program: its connection fails until it connects again
/// (SCARD_W_RESET_CARD), as one whose card was taken out. Run connects again to it.
#[test]
fn run_connects_again_to_a_card_reset_by_another_program() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = connected(&f);
    f.fail_next(reader::fake::Op::Status, reader::Error::ResetCard);
    let from = a.transcript.len();
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    run_connected_again_first(&a, from, READER, "a card with the same ATR as before", &ATR);
    assert_eq!(transmits(&f), 1);
}

/// A Direct connection talks to the reader, with or without a card: its run goes as before,
/// the card taken out. Whether the reader's state reads while the connection holds it (not on
/// Windows, as the fake; with pcsc-lite) or not: read, a look tells the card taken out.
#[test]
fn a_direct_connection_s_run_goes_without_a_card() {
    for readable in [false, true] {
        let f = FakeSystem::with_card(READER, &ATR);
        let mut a = app_with(&f);
        a.do_connect(Share::Direct, Proto::Any);
        a.settle();
        assert!(a.card_open, "{}", a.status);
        if readable {
            f.state.lock().unwrap().held_direct.clear();
        }
        look(&mut a);
        f.set_card(None);
        look(&mut a);
        assert_eq!(a.card_removed, readable, "told");
        a.scenario = script("reader: 01 02 03\n");
        a.reset_row_results();
        run_to_end(&mut a);
        let e = all_entries(&a);
        assert!(e.iter().any(|t| t.starts_with("Run: ")), "{e:?}");
        assert!(
            !e.iter()
                .any(|t| t.contains("Run connected again") || t.starts_with("No card in")),
            "{e:?}"
        );
    }
}

/// What an agent was allowed for the session ends when Run finds no card in the reader, as
/// when a look finds it taken out: the card put back may be another of the same ATR.
#[test]
fn an_agent_s_allowance_ends_when_run_finds_no_card() {
    const VERIFY: &str = "00 20 00 80 04 31 32 33 34";
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, true, true);
    assert!(!agent_reply(&mut a, &rx).error);

    f.set_card(None);
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    assert!(a.status.starts_with("No card in"), "{}", a.status);
    f.set_card(Some(FakeCard {
        atr: ATR.to_vec(),
        protocol: Protocol::T1,
    }));
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call("send", serde_json::json!({ "command": VERIFY }));
    let ap = asked_approval(&mut a);
    a.agent_answered(ap, false, false);
    assert!(agent_reply(&mut a, &rx).error);
}

/// Run connects again the way the connection was made, as Reconnect: not the way the window's
/// choices say now.
#[test]
fn run_connects_again_the_way_the_connection_was_made() {
    const OTHER: [u8; 4] = [0x3B, 0x02, 0x14, 0x51];
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT_DEMO, &[0x90, 0x00]);
    let mut a = app_with(&f);
    a.do_connect(Share::Exclusive, Proto::Any);
    a.settle();
    assert!(a.card_open, "{}", a.status);
    a.share = Share::Shared;
    f.set_card(Some(FakeCard {
        atr: OTHER.to_vec(),
        protocol: Protocol::T1,
    }));
    let from = a.transcript.len();
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    let e = &all_entries(&a)[from..];
    assert!(
        e[1].starts_with(&format!("Connected to {READER} (Exclusive")),
        "{e:?}"
    );
    assert_eq!(
        a.card_info.as_ref().map(|c| c.share),
        Some(Share::Exclusive)
    );
}

/// A phone that isn't there (its app off the screen): Run goes as before, and its first
/// command says why it fails; nothing connects again, and it says nothing of a card.
#[test]
fn run_with_the_phone_away_goes_as_before() {
    let (mut a, sim) = on_the_phone_with_its_card();
    sim.away(true);
    select_demo_script(&mut a, 1);
    run_to_end(&mut a);
    let e = all_entries(&a);
    assert!(e.iter().any(|t| t.starts_with("Run: ")), "{e:?}");
    assert!(
        !e.iter()
            .any(|t| t.contains("Run connected again") || t.starts_with("No card in")),
        "{e:?}"
    );
    assert!(a.status.starts_with("Run stopped"), "{}", a.status);
}

/// A card taken out and put back between two looks: the reader's count of cards in and out
/// tells it (PC/SC's event count, a phone's cards that left), where presence alone doesn't.
#[test]
fn a_card_taken_out_and_put_back_between_two_looks_is_told() {
    fn out_and_back(a: &mut ApduStudio, name: &str, out_and_in: &dyn Fn()) {
        look(a);
        let n = a.transcript.notes(Level::Info).len();
        out_and_in();
        look(a);
        let notes = a.transcript.notes(Level::Info);
        assert_eq!(notes.len(), n + 2, "{notes:?}");
        assert_eq!(notes[n], format!("Card removed from {name}"));
        assert!(notes[n + 1].starts_with(&format!("Card inserted in {name}")));
        assert!(a.card_removed, "the connection is lost");
        assert!(a.status.contains("Reconnect"), "{}", a.status);
        // Told once; after Reconnect, a look tells nothing.
        look(a);
        assert_eq!(a.transcript.notes(Level::Info).len(), n + 2);
        a.do_reconnect();
        a.settle();
        assert!(a.card_open && !a.card_removed, "{}", a.status);
        look(a);
        look(a);
        let last = a.transcript.notes(Level::Info);
        assert!(
            !last[n + 2..].iter().any(|t| t.starts_with("Card ")),
            "{last:?}"
        );
    }
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    out_and_back(&mut a, READER, &|| {
        f.set_card(None);
        f.set_card(Some(FakeCard {
            atr: ATR.to_vec(),
            protocol: Protocol::T1,
        }));
    });
    let (mut a, sim) = on_the_phone_with_its_card();
    out_and_back(&mut a, crate::demo::PHONE_READER, &|| {
        sim.lay(false);
        sim.lay(true);
    });
}

/// Phone link §10.2: a phone can't cut a card's power. The window's Disconnect, Power down
/// chosen as by default (or Eject), resets the card instead, which drops what was verified,
/// and ends the connection, saying so without claiming the power went: left as it was, a
/// verified PIN would stay verified for whoever connects next. A card that had left the phone
/// needs no reset; a reset that fails (the link down) leaves the card, with a warning, Reset
/// chosen too. Leave disconnects as asked.
#[test]
fn disconnect_from_a_phone_with_power_down_chosen_resets_the_card() {
    const DROPS: &str = "which drops its selected application and what was verified (the phone \
                         doesn't say whether the card lost its power).";
    for mode in [Disp::PowerDown, Disp::Eject] {
        let (mut a, sim) = on_the_phone_with_its_card();
        assert_eq!(a.disp, Disp::PowerDown, "the window's default");
        a.do_disconnect(mode);
        a.settle();
        assert!(!a.card_open, "{mode:?}: {}", a.status);
        assert_eq!(sim.resets(), 1, "{mode:?}: the card was reset");
        assert_eq!(
            last_note(&a),
            format!(
                "Disconnected. A phone can't cut a card's power: ApduStudio reset the card \
                 instead: the phone activated it again, {DROPS}"
            )
        );
        assert!(
            a.status.ends_with("the card was reset instead."),
            "{}",
            a.status
        );
    }
    // Reset, as asked, and said as what the phone did.
    let (mut a, sim) = on_the_phone_with_its_card();
    a.do_disconnect(Disp::Reset);
    a.settle();
    assert!(!a.card_open, "{}", a.status);
    assert_eq!(sim.resets(), 1);
    assert_eq!(
        last_note(&a),
        format!("Disconnected (reset): the phone activated the card again, {DROPS}")
    );
    // A card that had left the phone: nothing to reset.
    let (mut a, sim) = on_the_phone_with_its_card();
    sim.lay(false);
    a.do_disconnect(Disp::PowerDown);
    a.settle();
    assert!(!a.card_open, "{}", a.status);
    assert_eq!(sim.resets(), 0);
    assert_eq!(
        last_note(&a),
        "Disconnected. A phone can't cut a card's power, and the card had already left the \
         phone: nothing to reset."
    );
    // The person at the phone stopped its link: the reset fails, and the card is left, with a
    // warning that says what to do, Reset chosen too.
    for (mode, cant) in [
        (
            Disp::PowerDown,
            "A phone can't cut a card's power, and resetting",
        ),
        (Disp::Reset, "Resetting"),
    ] {
        let (mut a, sim) = on_the_phone_with_its_card();
        sim.stop("the person stopped it");
        a.do_disconnect(mode);
        a.settle();
        assert!(!a.card_open, "{mode:?}: {}", a.status);
        assert_eq!(sim.resets(), 0);
        let told = a.transcript.notes(Level::Warning);
        assert!(
            told.iter().any(|m| m.starts_with(&format!(
                "Disconnected, leaving the card as it was. {cant} it failed: "
            )) && m.ends_with(
                ". What was verified may still be: take the card away from the phone, then \
                 lay it back."
            )),
            "{mode:?}: {told:?}"
        );
        assert!(
            a.status.ends_with("the card stays as it was."),
            "{}",
            a.status
        );
    }
    // Leave, as asked: nothing sent.
    let (mut a, sim) = on_the_phone_with_its_card();
    a.do_disconnect(Disp::Leave);
    a.settle();
    assert!(!a.card_open, "{}", a.status);
    assert_eq!(last_note(&a), "Disconnected (leave)");
    assert_eq!(sim.resets(), 0);
}

// ------------------------------------------------- agents' calls while the person is busy

/// What the window answers an agent's call that didn't start while it waits for the person.
fn waits_for_the_person(what: &str, tool: &str) -> String {
    format!(
        "ApduStudio's window waits for the person: {what}. Your {tool} didn't start: call it \
         again once they have answered; readers, exchanges and describe answer meanwhile."
    )
}

/// About only shows: an agent's call goes while it is open, and the approval the call asks
/// shows in front of it.
#[test]
fn an_agent_s_call_goes_while_about_is_open_and_its_approval_shows_first() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.answer(&VERIFY, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.dialogs.push_back(dialogs::Dialog::About);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": scenario::hex_spaced(&VERIFY) }),
    );
    // `approve` takes the approval from the front.
    assert_eq!(approve(&mut a, true, false), vec![VERIFY.to_vec()]);
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(
        matches!(a.dialogs.front(), Some(dialogs::Dialog::About)),
        "About is still open"
    );
}

/// While a run's form waits for the person, an agent's call that needs the card is answered at
/// once that it didn't start, and why, and the person is told in the exchanges; nothing is
/// sent. `readers` and `exchanges` go all the same, leaving the status bar as it was. Once the
/// form is answered and the run ended, the call goes.
#[test]
fn an_agent_s_call_is_answered_at_once_while_a_run_s_form_waits_for_the_person() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    let mut a = connected(&f);
    let p = js_script(
        "agent-form",
        r#"
import { reader } from "apdustudio";
export const params = { code: { label: "Code", type: "text", default: "" } };
export default function () { reader().send("00 84 00 00 08").expect("90 00"); }
"#,
    );
    a.open_path(p);
    a.start_js_run();
    a.settle();
    let end = Instant::now() + Duration::from_secs(10);
    while !matches!(a.dialogs.front(), Some(dialogs::Dialog::Form { .. })) {
        assert!(
            Instant::now() < end,
            "the run asked no parameters: {}",
            a.status
        );
        a.step_js(false);
        a.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    let before = transmits(&f);
    let t = Instant::now();
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "at once: {:?}",
        t.elapsed()
    );
    assert!(r.error);
    assert_eq!(
        r.text,
        waits_for_the_person("their script's form of parameters is open", "send")
    );
    assert_eq!(
        last_note(&a),
        "Test Agent: send 00 84 00 00 08\nNot started, as the window waits for you: it is told \
         to call again."
    );
    assert_eq!(transmits(&f), before, "nothing was sent");
    // What needs no card goes, beside the form; the status bar stays the person's.
    let status = a.status.clone();
    let r = agent(&mut a, "readers", serde_json::json!({}));
    assert!(!r.error && r.text.contains(READER), "{}", r.text);
    let r = agent(&mut a, "exchanges", serde_json::json!({}));
    assert!(!r.error, "{}", r.text);
    assert_eq!(a.status, status);
    assert!(a.running, "the run goes on");
    // The form's Cancel ends the run; then the call goes.
    let Some(dialogs::Dialog::Form {
        fields,
        texts,
        reply,
        ..
    }) = a.dialogs.pop_front()
    else {
        panic!("the form is open");
    };
    a.form_answered(fields, texts, reply, false);
    while a.running {
        assert!(Instant::now() < end, "the run never ended: {}", a.status);
        a.step_js(false);
        a.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    assert_eq!(transmits(&f), before + 1);
}

/// Connect waiting for a card waits for the person to put it in: an agent's call that needs
/// the card is answered at once.
#[test]
fn an_agent_s_call_is_answered_at_once_while_connect_waits_for_a_card() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.set_card(None);
    let mut a = app_with(&f);
    a.do_connect(Share::Shared, Proto::Any);
    a.settle();
    assert!(a.waiting.is_some());
    let r = agent(&mut a, "connect", serde_json::json!({ "reader": READER }));
    assert!(r.error);
    assert_eq!(
        r.text,
        waits_for_the_person("Connect waits for a card in Test Reader 0", "connect")
    );
    assert!(a.waiting.is_some(), "the window still waits");
}

/// A command of the person's that the reader takes a while to answer: an agent's call waits
/// for it, then goes. One that still goes on after `AGENT_WAIT`: the call is answered that
/// the window is busy, and the person is told.
#[test]
fn an_agent_s_call_waits_for_the_person_s_command_then_goes_or_is_told() {
    use super::agent::AGENT_WAIT;
    let f = hanging_reader();
    let mut a = connected(&f);
    a.command_text = scenario::hex_spaced(&HANGS);
    a.do_transmit();
    assert!(a.worker.busy(), "the person's command is on its way");
    let rx = a.agent_test_call("send", serde_json::json!({ "command": "00 84 00 00 08" }));
    for _ in 0..20 {
        a.pump();
        a.serve_agents();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(rx.try_recv().is_err(), "the call waits");
    assert!(a.agent_busy().is_none());
    f.release();
    let r = agent_reply(&mut a, &rx);
    assert!(!r.error, "{}", r.text);
    assert!(r.text.contains("01 02 03 04 05 06 07 08"), "{}", r.text);

    // The person's command still goes on after AGENT_WAIT.
    f.hang_on(&HANGS);
    a.settle();
    a.command_text = scenario::hex_spaced(&HANGS);
    a.do_transmit();
    let rx = a.agent_test_call("connect", serde_json::json!({ "reader": READER }));
    a.pump();
    a.serve_agents();
    assert!(rx.try_recv().is_err(), "the call waits");
    a.agent_test_wait(AGENT_WAIT);
    let r = agent_reply(&mut a, &rx);
    assert!(r.error);
    assert_eq!(
        r.text,
        "ApduStudio's window is busy: their command or connection on Test Reader 0 still went \
         on after 5 s. Your connect didn't start: call it again once it ends; readers, \
         exchanges and describe answer meanwhile."
    );
    assert_eq!(
        last_note(&a),
        "Test Agent: connect Test Reader 0\nNot started, as your command or connection on Test \
         Reader 0 still went on after 5 s: it is told to call again."
    );
    f.release();
    a.settle();
    assert!(a.card_open, "{}", a.status);
}

/// The Phones dialog only shows and sets: an agent's call goes while it is open, and the
/// approval the call asks shows in front of it. A phone that asks to pair waits for the
/// person: a call that needs the card is answered at once.
#[test]
fn an_agent_s_call_goes_while_phones_is_open_and_waits_for_no_pairing() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&CHALLENGE, &[1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x00]);
    f.answer(&VERIFY, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.dialogs.push_back(dialogs::Dialog::Phones);
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(!r.error, "{}", r.text);
    let rx = a.agent_test_call(
        "send",
        serde_json::json!({ "command": scenario::hex_spaced(&VERIFY) }),
    );
    assert_eq!(approve(&mut a, true, false), vec![VERIFY.to_vec()]);
    assert!(!agent_reply(&mut a, &rx).error);
    assert!(matches!(a.dialogs.front(), Some(dialogs::Dialog::Phones)));
    // A phone asks to pair, in front of Phones: the person is asked.
    let (ask, _pairings) = pair_asked(crate::reader::phone::tls::Fingerprint([7; 32]));
    let ask = phones::PairAsk::asked(ask, &a.settings.phones);
    a.dialogs.push_front(dialogs::Dialog::Pair(ask));
    let r = agent(
        &mut a,
        "send",
        serde_json::json!({ "command": "00 84 00 00 08" }),
    );
    assert!(r.error);
    assert_eq!(
        r.text,
        waits_for_the_person(
            "a phone asks to pair with this PC, and they are asked whether to accept it",
            "send"
        )
    );
    let r = agent(&mut a, "readers", serde_json::json!({}));
    assert!(!r.error, "{}", r.text);
}
