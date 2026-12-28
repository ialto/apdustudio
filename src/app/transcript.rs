// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The session's exchanges: every command sent and its answer, and what happened around them
//! (connections, readings, warnings), in order. It is what the window shows; the log file is
//! written apart from it (`journal`).

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use super::local_time::Stamp;
use crate::decode;
use crate::js::host::View;
use crate::runner::Numbers;

/// Most entries kept; the oldest go first, so a long session can't fill the memory.
pub(super) const MAX_ENTRIES: usize = 5000;

/// Where a command went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channel {
    /// SCardTransmit to the card.
    Card,
    /// A CCID escape (SCardControl) to the reader.
    Escape,
}

/// The reader a script's command went to, in a run with several readers (`meta.readers`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Via {
    pub(super) alias: String,
    pub(super) reader: String,
}

/// What the answer was checked against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// No expected answer.
    Unchecked,
    Passed,
    /// The answer differs from the expected one: why.
    Failed(String),
}

/// Who decoded a tree that `send`'s `decode` gave.
pub(super) const SCRIPT: &str = "the script";

/// A tree decoded from an exchange's bytes by a script (`send`'s `decode`) or a registered
/// decoder.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Decoded {
    /// Who decoded it: "the script", or a decoder's module.
    pub(super) by: String,
    /// The bytes its positions count from: the answer's data, most often.
    pub(super) source: Vec<u8>,
    pub(super) tree: decode::Field,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    Info,
    Warning,
    Error,
    /// An entry of the JavaScript console, as typed.
    Console,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Body {
    Exchange {
        channel: Channel,
        sent: Vec<u8>,
        /// The answer, or why there is none.
        reply: Result<Vec<u8>, String>,
        /// How long the card took: through a phone, the phone's measure, without the network.
        took: Option<Duration>,
        verdict: Verdict,
        /// The clear command `sent` wraps (secure messaging), as the script gave it.
        plain: Option<Vec<u8>>,
        /// Through a phone, the round trip, the network included (`card::Timed`).
        round_trip: Option<Duration>,
        decoded: Vec<Decoded>,
        /// The alias and reader it went to, in a script with several readers.
        via: Option<Via>,
    },
    Note {
        level: Level,
        text: String,
        /// The ATRs the note shows, with whose each is (a reader's name), so the detail can
        /// decode them from their bytes rather than from the text.
        atrs: Vec<(String, Vec<u8>)>,
        /// An answer the note stands for (one put together from several commands after 61xx
        /// or 6Cxx), which the detail decodes.
        answer: Option<Vec<u8>>,
        /// A value a script shows (`show()`): the detail shows it, the note's text is its title.
        view: Option<View>,
        /// What a reader told of its card, decoded (Card info through a phone): the detail
        /// shows it before the ATRs.
        told: Option<Box<Told>>,
    },
}

/// Fields decoded where they came from rather than from one run of bytes, under a title: what a
/// phone told of its card. Laid out in the detail as an ATR's fields are.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Told {
    pub(super) title: String,
    /// The bytes the fields are placed in, one after another.
    pub(super) source: Vec<u8>,
    pub(super) fields: Vec<decode::Field>,
}

impl Body {
    /// Whether the detail shows more than the list: every exchange, and a note with an ATR or
    /// an answer.
    pub(super) fn has_detail(&self) -> bool {
        match self {
            Body::Exchange { .. } => true,
            Body::Note {
                atrs,
                answer,
                view,
                told,
                ..
            } => !atrs.is_empty() || answer.is_some() || view.is_some() || told.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    /// Unique in the session, never reused: selection follows it.
    pub(super) id: u64,
    /// When it came, by the clock on the wall: its time of day is shown, and a line with its
    /// day before the first entry of each day (`day_lines`).
    pub(super) at: Stamp,
    pub(super) body: Body,
}

pub(super) struct Transcript {
    entries: VecDeque<Entry>,
    /// The entries' ids, from 0: an exchange's is the number its command took as it went
    /// (`runner::Numbers`), which a phone shows with it and the `exchanges` tool lists it by.
    numbers: Numbers,
    /// The entry shown in detail.
    pub(super) selected: Option<u64>,
    /// The notes of a card's connection: the registered decoders start again there.
    connections: HashSet<u64>,
    /// The notes of a script's other readers connected (or reset): the decoders start again
    /// for each of their ATRs' readers.
    other_readers: HashSet<u64>,
}

impl Transcript {
    pub(super) fn new() -> Self {
        Transcript {
            entries: VecDeque::new(),
            numbers: Numbers::from(0),
            selected: None,
            connections: HashSet::new(),
            other_readers: HashSet::new(),
        }
    }

    fn push(&mut self, body: Body) -> u64 {
        self.push_as(None, body)
    }

    /// Adds an entry whose id was taken before (`numbers`), or the next.
    fn push_as(&mut self, id: Option<u64>, body: Body) -> u64 {
        let id = id.unwrap_or_else(|| self.numbers.take());
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry {
            id,
            at: Stamp::now(),
            body,
        });
        id
    }

    pub(super) fn note(&mut self, level: Level, text: impl Into<String>) {
        self.note_atrs(level, text, Vec::new());
    }

    /// A note with the number its command took as it went (`numbers`), if it took one: a
    /// command skipped.
    pub(super) fn note_as(&mut self, number: Option<u64>, level: Level, text: impl Into<String>) {
        self.push_as(
            number,
            Body::Note {
                level,
                text: text.into(),
                atrs: Vec::new(),
                answer: None,
                view: None,
                told: None,
            },
        );
    }

    /// A note that shows ATRs; the detail decodes them.
    pub(super) fn note_atrs(
        &mut self,
        level: Level,
        text: impl Into<String>,
        atrs: Vec<(String, Vec<u8>)>,
    ) {
        self.push(Body::Note {
            level,
            text: text.into(),
            atrs,
            answer: None,
            view: None,
            told: None,
        });
    }

    /// A note with what a reader told of its card, decoded, and the ATR it built: the detail
    /// lays out both. Returns its id.
    pub(super) fn note_told(
        &mut self,
        text: impl Into<String>,
        told: Told,
        atrs: Vec<(String, Vec<u8>)>,
    ) -> u64 {
        self.push(Body::Note {
            level: Level::Info,
            text: text.into(),
            atrs,
            answer: None,
            view: None,
            told: Some(Box::new(told)),
        })
    }

    /// A value a script shows, under `title`; returns its id.
    pub(super) fn note_view(&mut self, title: String, view: View) -> u64 {
        self.push(Body::Note {
            level: Level::Info,
            text: title,
            atrs: Vec::new(),
            answer: None,
            view: Some(view),
            told: None,
        })
    }

    /// The id of the last entry.
    pub(super) fn last_id(&self) -> Option<u64> {
        self.entries.back().map(|e| e.id)
    }

    /// The note of a card's connection in `reader`, with its ATR.
    pub(super) fn note_connected(&mut self, text: impl Into<String>, reader: &str, atr: Vec<u8>) {
        let atrs = if atr.is_empty() {
            Vec::new()
        } else {
            vec![(reader.to_string(), atr)]
        };
        self.note_atrs(Level::Info, text, atrs);
        if let Some(id) = self.last_id() {
            self.connections.insert(id);
        }
    }

    pub(super) fn is_connection(&self, id: u64) -> bool {
        self.connections.contains(&id)
    }

    /// A note that a script's readers other than the connected card's were connected (or
    /// reset): `atrs` gives each one's name and ATR.
    pub(super) fn note_other_readers(
        &mut self,
        text: impl Into<String>,
        atrs: Vec<(String, Vec<u8>)>,
    ) {
        self.note_atrs(Level::Info, text, atrs);
        if let Some(id) = self.last_id() {
            self.other_readers.insert(id);
        }
    }

    pub(super) fn is_other_readers(&self, id: u64) -> bool {
        self.other_readers.contains(&id)
    }

    /// The id the next entry will have.
    pub(super) fn next_id(&self) -> u64 {
        self.numbers.next()
    }

    /// Where the entries' ids come from: a command takes its exchange's as it goes, and its
    /// entry gets it (`exchange_as`).
    pub(super) fn numbers(&self) -> Numbers {
        self.numbers.clone()
    }

    /// Forgets the registered decoders' trees (they are about to decode again): a script's
    /// stay.
    pub(super) fn forget_decoders(&mut self) {
        for e in self.entries.iter_mut() {
            if let Body::Exchange { decoded, .. } = &mut e.body {
                decoded.retain(|d| d.by == SCRIPT);
            }
        }
    }

    /// A note that stands for an answer put together from several commands; the detail
    /// decodes it.
    pub(super) fn note_answer(&mut self, level: Level, text: impl Into<String>, answer: Vec<u8>) {
        self.push(Body::Note {
            level,
            text: text.into(),
            atrs: Vec::new(),
            answer: Some(answer),
            view: None,
            told: None,
        });
    }

    /// Adds an exchange; returns its id.
    pub(super) fn exchange(
        &mut self,
        channel: Channel,
        sent: Vec<u8>,
        reply: Result<Vec<u8>, String>,
        took: Option<Duration>,
        verdict: Verdict,
    ) -> u64 {
        self.exchange_as(None, channel, sent, reply, took, verdict)
    }

    /// Adds an exchange with the number its command took as it went (`numbers`), if it took
    /// one; returns its id.
    pub(super) fn exchange_as(
        &mut self,
        number: Option<u64>,
        channel: Channel,
        sent: Vec<u8>,
        reply: Result<Vec<u8>, String>,
        took: Option<Duration>,
        verdict: Verdict,
    ) -> u64 {
        self.push_as(
            number,
            Body::Exchange {
                channel,
                sent,
                reply,
                took,
                verdict,
                plain: None,
                round_trip: None,
                decoded: Vec::new(),
                via: None,
            },
        )
    }

    /// Exchange `id`'s entry, if it is still kept.
    fn exchange_mut(&mut self, id: u64) -> Option<&mut Body> {
        self.entries
            .iter_mut()
            .find(|e| e.id == id)
            .map(|e| &mut e.body)
            .filter(|b| matches!(b, Body::Exchange { .. }))
    }

    /// Gives exchange `id` the clear command it wraps.
    pub(super) fn set_plain(&mut self, id: u64, command: Vec<u8>) {
        if let Some(Body::Exchange { plain, .. }) = self.exchange_mut(id) {
            *plain = Some(command);
        }
    }

    /// Gives exchange `id` its round trip, through a reader that measures the card's time.
    pub(super) fn set_round_trip(&mut self, id: u64, time: Option<Duration>) {
        if let Some(Body::Exchange { round_trip, .. }) = self.exchange_mut(id) {
            *round_trip = time;
        }
    }

    /// Gives exchange `id` the alias and reader it went to.
    pub(super) fn set_via(&mut self, id: u64, to: Via) {
        if let Some(Body::Exchange { via, .. }) = self.exchange_mut(id) {
            *via = Some(to);
        }
    }

    /// Adds a decoded tree to exchange `id`.
    pub(super) fn add_decoded(&mut self, id: u64, d: Decoded) {
        if let Some(Body::Exchange { decoded, .. }) = self.exchange_mut(id) {
            decoded.push(d);
        }
    }

    /// The id of the last exchange.
    pub(super) fn last_exchange_id(&self) -> Option<u64> {
        self.entries
            .iter()
            .rev()
            .find(|e| matches!(e.body, Body::Exchange { .. }))
            .map(|e| e.id)
    }

    /// Sets the verdict of exchange `id` (a script checked its answer after it arrived).
    pub(super) fn set_verdict(&mut self, id: u64, v: Verdict) {
        if let Some(Entry {
            body: Body::Exchange { verdict, .. },
            ..
        }) = self.entries.iter_mut().find(|e| e.id == id)
        {
            *verdict = v;
        }
    }

    /// Sets the verdict of the last exchange (its answer was checked after it arrived).
    pub(super) fn set_last_verdict(&mut self, v: Verdict) {
        let last = self
            .entries
            .iter_mut()
            .rev()
            .find(|e| matches!(e.body, Body::Exchange { .. }));
        if let Some(Entry {
            body: Body::Exchange { verdict, .. },
            ..
        }) = last
        {
            *verdict = v;
        }
    }

    pub(super) fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.iter()
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.selected = None;
        self.connections.clear();
        self.other_readers.clear();
    }

    /// The last exchange, if any.
    #[cfg(test)]
    pub(super) fn last_exchange(&self) -> Option<&Body> {
        self.entries
            .iter()
            .rev()
            .map(|e| &e.body)
            .find(|b| matches!(b, Body::Exchange { .. }))
    }

    /// The texts of the notes at `level`, oldest first.
    #[cfg(test)]
    pub(super) fn notes(&self, level: Level) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(|e| match &e.body {
                Body::Note { level: l, text, .. } if *l == level => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The whole transcript as plain text (the golden dump).
    #[cfg(test)]
    pub(super) fn to_text(&self) -> String {
        self.to_text_of(&Filter::default())
    }

    /// The entries `filter` lets through, as plain text, each day's first after a line with
    /// its day.
    pub(super) fn to_text_of(&self, filter: &Filter) -> String {
        let shown: Vec<&Entry> = self.entries.iter().filter(|e| filter.matches(e)).collect();
        let mut out = String::new();
        for (e, day) in shown.iter().zip(day_lines(&shown)) {
            if let Some(day) = day {
                out.push_str(&day);
                out.push('\n');
            }
            out.push_str(&entry_text(e, true));
            out.push('\n');
        }
        out
    }
}

/// Which entries the list shows: those holding a text (hex or words; spaces and case don't
/// count), and only problems if asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Filter {
    pub(super) text: String,
    pub(super) problems_only: bool,
}

impl Filter {
    pub(super) fn is_active(&self) -> bool {
        self.problems_only || !squeeze(&self.text).is_empty()
    }

    pub(super) fn matches(&self, e: &Entry) -> bool {
        if self.problems_only && !is_problem(&e.body) {
            return false;
        }
        let q = squeeze(&self.text);
        q.is_empty() || squeeze(&entry_text(e, false)).contains(&q)
    }
}

/// Upper case without white space, so "6a 82" finds "6A82" and "00b2" finds "00 B2 01".
fn squeeze(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

/// A failure or a warning: an exchange that failed, didn't give the expected answer, or ended
/// with a status word other than 9000 or 61xx; a note of a warning or an error.
pub(super) fn is_problem(b: &Body) -> bool {
    match b {
        Body::Note { level, .. } => matches!(level, Level::Warning | Level::Error),
        Body::Exchange { reply: Err(_), .. }
        | Body::Exchange {
            verdict: Verdict::Failed(_),
            ..
        } => true,
        Body::Exchange {
            channel: Channel::Card,
            reply: Ok(r),
            ..
        } => !matches!(r.as_slice(), [.., 0x90, 0x00] | [.., 0x61, _]),
        Body::Exchange { .. } => false,
    }
}

/// For each entry shown, the line with its day when it is the first shown of its day: the
/// first of all, and each one whose day isn't the one before's.
pub(super) fn day_lines(shown: &[&Entry]) -> Vec<Option<String>> {
    let mut last = None;
    shown
        .iter()
        .map(|e| {
            let day = e.at.date();
            (last.replace(day) != Some(day)).then(|| e.at.day_line())
        })
        .collect()
}

/// Bytes as "00 A4 04 00".
pub(super) use crate::scenario::hex_spaced as hex;

pub(super) fn channel_label(c: Channel) -> &'static str {
    match c {
        Channel::Card => "card",
        // Where it went, as a script's `reader:` line, the report and agents (`to`) say.
        Channel::Escape => "reader",
    }
}

/// Where an exchange went, as the list shows it: "card", "reader", or a script's alias
/// ("sam", "sam reader").
pub(super) fn exchange_label(c: Channel, via: Option<&Via>) -> String {
    match (via, c) {
        (None, c) => channel_label(c).to_string(),
        (Some(v), Channel::Card) => v.alias.clone(),
        (Some(v), Channel::Escape) => format!("{} reader", v.alias),
    }
}

/// An exchange's number, "#12", right-aligned in `width` columns and followed by two spaces:
/// under the time, the number a phone shows with the command (phone link §9.5).
pub(super) fn number_lead(id: u64, width: usize) -> String {
    format!("{:>width$}  ", format!("#{id}"))
}

/// What a note with a tree in the detail says after its line, in the list only: Copy, Save and
/// Find leave it out.
pub(super) const SELECT_HINT: &str = " Select it for the details.";

/// One entry as text: its time of day (optional), then the sent and received lines, the second
/// under the exchange's number. A note with a tree (Card info, the readings) has its fields
/// under its line, indented, as the detail gives them, so that Copy, Save and Find hold what it
/// read; the list shows the line alone.
pub(super) fn entry_text(e: &Entry, with_clock: bool) -> String {
    let t = if with_clock {
        format!("{}  ", e.at.time())
    } else {
        String::new()
    };
    match &e.body {
        Body::Note {
            level, text, told, ..
        } => {
            let mark = match level {
                Level::Info => "",
                Level::Warning => "! ",
                Level::Error => "!! ",
                Level::Console => "js> ",
            };
            let text = if *level == Level::Console {
                text.replace('\n', "\n    ")
            } else {
                text.strip_suffix(SELECT_HINT).unwrap_or(text).to_string()
            };
            let mut out = format!("{t}{mark}{text}");
            if let Some(told) = told {
                let pad = " ".repeat(t.len() + mark.len() + 2);
                out.push_str(&format!("\n{pad}{}:", told.title));
                for line in decode::to_text(&told.fields, &told.source).lines() {
                    out.push_str(&format!("\n{pad}{line}"));
                }
            }
            out
        }
        Body::Exchange {
            channel,
            sent,
            reply,
            took,
            verdict,
            via,
            ..
        } => {
            let pad = number_lead(e.id, t.len().saturating_sub(2));
            let ms = took
                .map(|d| format!("  {} ms", d.as_millis()))
                .unwrap_or_default();
            let got = match reply {
                Ok(r) => hex(r),
                Err(why) => format!("({why})"),
            };
            let check = match verdict {
                Verdict::Unchecked => String::new(),
                Verdict::Passed => "  OK".into(),
                Verdict::Failed(why) => format!("  FAIL: {}", why.replace('\n', " ")),
            };
            format!(
                "{t}> {}  [{}]\n{pad}< {got}{ms}{check}",
                hex(sent),
                exchange_label(*channel, via.as_ref())
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note has a detail through its tree alone, as Card info of a card with no ATR (NFC-F,
    /// NFC-V) has; a note with nothing to decode has none. Copy and Find leave the selection
    /// hint out, and hold the tree's fields under the line.
    #[test]
    fn a_note_with_a_tree_alone_has_a_detail() {
        let mut t = Transcript::new();
        t.note(Level::Info, "Connected");
        let plain = t.entries().last().unwrap().body.has_detail();
        assert!(!plain, "nothing to decode");
        let told = Told {
            title: "As the phone gives it".into(),
            source: vec![0xA1, 0x23],
            fields: vec![crate::decode::field(
                crate::decode::Span::bytes(0, 2),
                "System code",
                "Shown as it is",
                "",
            )],
        };
        let id = t.note_told(
            format!("Card info, R: an NFC-F card.{SELECT_HINT}"),
            told,
            vec![],
        );
        let e = t.entries().find(|e| e.id == id).unwrap().clone();
        assert!(e.body.has_detail());
        assert_eq!(
            entry_text(&e, false),
            "Card info, R: an NFC-F card.\n  As the phone gives it:\n  A1 23  System code  Shown \
             as it is"
        );
        let find = |text: &str| {
            Filter {
                text: text.into(),
                problems_only: false,
            }
            .matches(&e)
        };
        assert!(!find("Select it"));
        assert!(find("system code"), "Find looks in the fields");
        assert!(find("a123"), "and in their bytes");
    }

    /// The exchanges after a night: each entry with its time of day, and a line with the
    /// day before the session's first entry and before the first of the next day, in the text
    /// as in the list (`day_lines`).
    #[test]
    fn a_line_with_the_day_opens_the_session_and_each_new_day() {
        use crate::app::local_time::{tests::sunday, Stamp};
        let mut t = Transcript::new();
        let at = |t: &mut Transcript, s: Stamp| {
            if let Some(e) = t.entries.back_mut() {
                e.at = s;
            }
        };
        t.note(Level::Info, "Connected");
        at(&mut t, sunday());
        t.note(Level::Warning, "Card removed");
        at(
            &mut t,
            Stamp {
                hour: 23,
                minute: 59,
                second: 59,
                milli: 999,
                ..sunday()
            },
        );
        t.note(Level::Info, "Linked");
        let monday = Stamp {
            day: 21,
            hour: 0,
            minute: 0,
            second: 1,
            milli: 0,
            ..sunday()
        };
        at(&mut t, monday);
        assert_eq!(
            t.to_text(),
            "Sunday 20 December 2026\n\
             11:13:05.123  Connected\n\
             23:59:59.999  ! Card removed\n\
             Monday 21 December 2026\n\
             00:00:01.000  Linked\n"
        );
        // Shown alone, the day's entry still says its day.
        let problems = Filter {
            problems_only: true,
            ..Filter::default()
        };
        assert_eq!(
            t.to_text_of(&problems),
            "Sunday 20 December 2026\n23:59:59.999  ! Card removed\n"
        );
    }

    #[test]
    fn the_oldest_entries_go_first_and_ids_stay_unique() {
        let mut t = Transcript::new();
        for i in 0..MAX_ENTRIES + 3 {
            t.note(Level::Info, format!("{i}"));
        }
        assert_eq!(t.len(), MAX_ENTRIES);
        let first = t.entries().next().expect("entries");
        assert_eq!(first.id, 3);
        assert_eq!(t.notes(Level::Info).first().map(String::as_str), Some("3"));
    }

    #[test]
    fn a_verdict_lands_on_the_last_exchange() {
        let mut t = Transcript::new();
        t.exchange(
            Channel::Card,
            vec![0x00, 0xA4],
            Ok(vec![0x90, 0x00]),
            None,
            Verdict::Unchecked,
        );
        t.note(Level::Warning, "between");
        t.set_last_verdict(Verdict::Failed("Compare error!".into()));
        let text = t.to_text();
        assert!(text.contains("> 00 A4  [card]"), "{text}");
        assert!(text.contains("< 90 00  FAIL: Compare error!"), "{text}");
        assert!(text.contains("! between"), "{text}");
    }

    /// Each exchange shows its number under its time, the answer's line beginning there; a
    /// note shows none.
    #[test]
    fn an_exchange_shows_its_number_under_its_time() {
        let mut t = Transcript::new();
        t.note(Level::Info, "Connected");
        t.exchange(
            Channel::Card,
            vec![0x00, 0xA4],
            Ok(vec![0x90, 0x00]),
            None,
            Verdict::Unchecked,
        );
        let text = t.to_text();
        // After the line with the day.
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert!(!lines[0].contains('#'), "{text}");
        assert_eq!(lines[2].trim_start(), "#1  < 90 00", "{text}");
        assert_eq!(lines[1].find('>'), lines[2].find('<'), "{text}");
        // The filter finds it by its number.
        let by = |q: &str| Filter {
            text: q.into(),
            ..Filter::default()
        };
        assert!(t.to_text_of(&by("#1")).contains("> 00 A4"));
    }

    #[test]
    fn the_filter_finds_hex_and_words_and_keeps_problems() {
        let mut t = Transcript::new();
        let ok = |t: &mut Transcript, sent: &[u8], reply: &[u8]| {
            t.exchange(
                Channel::Card,
                sent.to_vec(),
                Ok(reply.to_vec()),
                None,
                Verdict::Unchecked,
            )
        };
        ok(&mut t, &[0x00, 0xB2, 0x01, 0x0C, 0x00], &[0x01, 0x90, 0x00]);
        ok(&mut t, &[0x00, 0xB2, 0x02, 0x0C, 0x00], &[0x6A, 0x83]);
        ok(&mut t, &[0x00, 0xA4, 0x04, 0x00], &[0x61, 0x10]);
        t.exchange(
            Channel::Escape,
            vec![0x01],
            Ok(vec![0x6A, 0x83]),
            None,
            Verdict::Unchecked,
        );
        t.note(Level::Info, "Card removed from Reader 0");
        t.note(Level::Warning, "Command 3 skipped");
        let shown = |f: &Filter| t.entries().filter(|e| f.matches(e)).count();
        let find = |text: &str| Filter {
            text: text.into(),
            problems_only: false,
        };
        assert!(!Filter::default().is_active());
        assert_eq!(shown(&Filter::default()), 6);
        assert!(find("  ").matches(t.entries().next().expect("entry")));
        assert!(!find("  ").is_active());
        assert_eq!(shown(&find("6a83")), 2, "card and escape answers");
        assert_eq!(shown(&find("00 b2")), 2);
        assert_eq!(shown(&find("b2010c")), 1);
        assert_eq!(shown(&find("card REMOVED")), 1);
        let problems = Filter {
            text: String::new(),
            problems_only: true,
        };
        // 6A83 from the card and the warning; 9000, 61xx, the escape's answer and the
        // information note are not problems.
        assert_eq!(shown(&problems), 2);
        let both = Filter {
            text: "b2".into(),
            problems_only: true,
        };
        assert_eq!(shown(&both), 1);
        let copied = t.to_text_of(&both);
        // The day, then the exchange's two lines.
        assert_eq!(copied.lines().count(), 3, "{copied}");
        assert!(copied.contains("6A 83"));
    }
}
