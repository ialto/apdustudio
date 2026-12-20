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

/// The last exchange's answer (or error) and verdict.
fn last_reply(a: &ApduStudio) -> Option<(Result<Vec<u8>, String>, Verdict)> {
    match a.transcript.last_exchange() {
        Some(Body::Exchange { reply, verdict, .. }) => Some((reply.clone(), verdict.clone())),
        _ => None,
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
    let a = app_with(&FakeSystem::default());
    assert!(a.readers.is_empty());
    assert_eq!(
        a.status,
        "No smart card reader found. Plug one in, then Refresh."
    );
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
    let note = last_note(&a);
    assert!(note.contains("Vendor: ACME\n  Model: R-1"), "{note}");
    assert!(note.contains("CCID_ESC_COMMAND (0x42000001)"), "{note}");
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

#[test]
fn get_status_describes_each_reader() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = app_with(&f);
    a.do_get_status();
    a.settle();
    let n = last_note(&a);
    assert!(n.contains(READER), "{n}");
    assert!(n.contains("SCARD_STATE_PRESENT: a card is in"), "{n}");
    assert!(n.contains("ATR 3B 02 14 50"), "{n}");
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
    assert!(a.worker.busy(), "the first command is on its way");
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

/// Draws `frames` frames of the window headless, at the default size.
fn draw(a: &mut ApduStudio, dark: bool, frames: usize) {
    draw_at(a, dark, frames, WINDOW_SIZE);
}

fn draw_at(a: &mut ApduStudio, dark: bool, frames: usize, size: [f32; 2]) {
    draw_each(a, dark, frames, size, |_| {});
}

/// Draws `frames` frames and calls `each` after every one.
fn draw_each(
    a: &mut ApduStudio,
    dark: bool,
    frames: usize,
    size: [f32; 2],
    mut each: impl FnMut(&ApduStudio),
) {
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
        each(a);
    }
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
        .fold(Vec::new(), |mut places, p| {
            if !places.contains(&p) {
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
    let n = last_note(&a);
    for i in 0..12 {
        assert!(
            n.contains(&format!("{}. Test Reader {i}: ", i + 1)),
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
    assert!(get("System").contains(std::env::consts::OS));
    assert_eq!(get("Settings"), "settings-here.toml");
    assert!(get("Log file").ends_with("ApduStudio.log"));

    // Opened from the help, drawn, and closed with Enter.
    a.dialogs.push_back(dialogs::Dialog::About);
    draw(&mut a, false, 2);
    assert_eq!(a.dialogs.len(), 1, "it stays until answered");
    frames_with_keys(&mut a, &[Some(egui::Key::Enter)]);
    assert!(a.dialogs.is_empty(), "Enter closes it");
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
    let note = last_note(&a);
    assert!(
        note.contains("through a direct connection opened for it"),
        "{note}"
    );
    assert!(note.contains("Vendor: ACME"), "{note}");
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

/// Serves a JavaScript run until it ends, answering its forms with `answer`.
fn run_js_to_end(a: &mut ApduStudio, answer: &dyn Fn(&str) -> Option<String>) {
    a.start_js_run();
    for _ in 0..2000 {
        if !a.running {
            return;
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
    run_js_to_end(&mut a, &|name| match name {
        "file" => Some("3F00".into()),
        "n" => Some("2".into()),
        _ => None,
    });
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
    run_js_to_end(&mut a, &|_| None);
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
                "Reader of card".to_string(),
                READER.to_string()
            ),
            (
                "reader:sam".to_string(),
                "Reader of sam".to_string(),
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
    a.start_run();
    run_to_end(&mut a);
    let m = messages(&a);
    assert!(
        m.iter().any(|n| n.starts_with("The reader thread failed")),
        "{m:?}"
    );
    assert!(m.iter().any(|n| n == "The run stopped there."), "{m:?}");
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
/// it: a command the reader thread starts after the stop was given up all the same, and a look
/// sent before the command, answered after the stop, saw no stall yet. A JavaScript run gives
/// its wait up once, where a `.apdu` run gives it up again each frame until it ends.
#[test]
fn a_stop_s_reason_holds_for_the_command_it_gave_up_however_late_it_starts() {
    // The reader thread busy a moment: the command starts after the stop.
    let f = hanging_reader();
    let a = stop_at_once(&f, |a| {
        a.worker.call_quiet(
            |_| std::thread::sleep(Duration::from_millis(200)),
            |_: &mut ApduStudio, _| {},
        );
    });
    stall_told(&a, "when the run was stopped");
    f.release();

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
        last_note(&a).contains("Busy: it hasn't answered the command 00 B0 00 00 02, sent "),
        "{}",
        last_note(&a)
    );
    a.start_run();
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

/// The approval of a command a library declares as reading offers to trust the declaration;
/// the settings keep what the person trusts.
#[test]
fn an_approval_shows_every_command_of_a_script_and_its_iterations() {
    let f = FakeSystem::with_card(READER, &ATR);
    let mut a = connected(&f);
    let dir = std::env::temp_dir().join(format!("apdustudio-approve-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("many.apdu");
    let mut body = String::from("apdustudio-script 1\n");
    for i in 0..15 {
        body.push_str(&format!("card: 00 D6 00 {i:02X} 01 00\n"));
    }
    std::fs::write(&path, body).unwrap();
    let _rx = a.agent_test_call(
        "run",
        serde_json::json!({ "script": path.to_string_lossy(), "iterations": 2 }),
    );
    approval_asked(&mut a);
    let Some(dialogs::Dialog::Agent(ap)) = a.dialogs.front() else {
        unreachable!()
    };
    assert_eq!((ap.commands.len(), ap.times), (15, 2));
    let mut d = Driven::new();
    d.frame(&mut a, 0.05, Vec::new());
    d.frame(&mut a, 0.05, Vec::new());
    let said = format!(
        "It wants to run {}, 2 times over, which sends these 15 commands, which don't only read:",
        path.display()
    );
    assert_eq!(
        d.find(&said).len(),
        1,
        "the dialog says how many, and how many times"
    );
    let last = format!(
        "00 D6 00 0E 01 00    {}",
        crate::mcp::guard::name(Target::Card, &[0x00, 0xD6, 0x00, 0x0E, 0x01, 0x00])
    );
    assert_eq!(d.find(&last).len(), 1, "the 15th command is listed too");
    let _ = std::fs::remove_dir_all(&dir);
}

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

/// A card taken out after the connection: a command and Card state fail with PC/SC's
/// error and say to connect again; a run stops at its first command. It used to go on, each
/// command failing (Q13 of the audit, left as it was), until an end-to-end test saw 435 fail so.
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
    let again = "The card was removed or reset since the connection: connect again.";
    assert_eq!(messages(&a), [again]);
    a.do_card_state();
    a.settle();
    assert_eq!(a.status, removed);
    assert_eq!(messages(&a), [again, again]);

    a.scenario = script("step: a\ncard: 00A40000027F10\nstep: b\ncard: 00A40000027F10\n");
    run_to_end(&mut a);
    assert_eq!(
        a.status,
        "Run stopped, its connection lost: 0 passed, 1 failed. Reconnect, then Run again."
    );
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
        ["The card was removed or reset since the connection: connect again."]
    );
    a.do_transmit();
    a.settle();
    assert_eq!(
        last_reply(&a),
        Some((Ok(vec![0x90, 0x00]), Verdict::Unchecked))
    );
}

/// Unplugging the connected reader then Refresh: its connection is closed, not given to the
/// reader that takes its place in the list (F19).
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
/// once (F19).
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

/// Up while a row's answer is on its way: the row stays where its answer goes (F19).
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
/// Refresh, so the agent's calls don't wait for ever (F19).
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

/// A `.apdu` run goes at the card's pace, not a command a frame: a frame runs as many as fit
/// in its share (F20).
#[test]
fn an_apdu_run_sends_many_commands_a_frame() {
    let f = FakeSystem::with_card(READER, &ATR);
    f.answer(&SELECT, &[0x90, 0x00]);
    let mut a = connected(&f);
    a.opts.run_share = Duration::from_millis(8);
    a.scenario = script(&"card: 00A40000027F10\nexpect: 9000\n".repeat(60));
    let before = transmits(&f);
    a.start_run();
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

/// The command line's history, the CCID escape field's and the chosen reader are there again
/// in the next session (C10).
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

/// **Save...** writes the exchanges shown, as text or as JSON lines; **Add to script** turns
/// an exchange into a row that expects its answer's length and status word (C10).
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

// ------------------------------------------------------------ a run whose card leaves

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
    assert!(a.card_removed, "the connection is told lost");
    assert!(
        a.status.ends_with("Reconnect, then Run again."),
        "{}",
        a.status
    );
}

/// A JavaScript run of 300 iterations on `a`'s connection, whose card `take_away` takes away
/// after three: told before the command that fails, which ends the run (`ExchangeError`).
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

/// An end-to-end test: the card taken away at the 83rd of 300 iterations, the run went on,
/// each of its 435 commands left failing at once with SCARD_W_REMOVED_CARD, and the exchanges
/// told the card's leaving only after the run. A run looks at the reader between its commands
/// now, so the leaving is told where it happened, and stops at the first command that finds
/// the connection lost, saying to Reconnect; a JavaScript run looks before its commands too.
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
