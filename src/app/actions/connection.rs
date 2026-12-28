// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The readers and the connection: listing, choosing, connecting, waiting for a card, disconnecting.

use super::*;

impl ApduStudio {
    pub(in crate::app) fn start_resource_manager(&mut self) {
        self.worker.call(list_readers, |app: &mut ApduStudio, r| {
            let l = match r {
                Ok(l) => l,
                Err(e) => {
                    app.status = e.to_string();
                    return;
                }
            };
            if let Some(e) = l.open_error {
                app.status = format!(
                    "Can't reach the smart card service: {}",
                    card::error_text(e)
                );
                app.transcript.note(Level::Error, app.status.clone());
                return;
            }
            if !app.apply_listing(l.readers) {
                return;
            }
            if app.readers.is_empty() {
                app.status = app.no_reader();
            } else {
                // The reader of the last session, when it is there.
                let last = app.settings.last_reader.as_ref();
                let i = last.and_then(|r| app.readers.iter().position(|n| n == r));
                app.reader = Some(i.unwrap_or(0));
                app.status = format!("Reader: {}", app.reader_name());
                if app.opts.demo {
                    // `--show card-info`: the demo's phone, and its Card info in the detail.
                    let phone = app
                        .readers
                        .iter()
                        .position(|n| n == crate::demo::PHONE_READER);
                    let card_info = app.opts.show == Some(crate::Show::CardInfo);
                    if let Some(i) = phone.filter(|_| card_info) {
                        app.reader = Some(i);
                        app.status = format!("Reader: {}", app.reader_name());
                    }
                    // The simulated card is always there: connect at once.
                    app.do_connect(app.share, app.proto);
                    if card_info {
                        app.do_card_info();
                    }
                }
            }
        });
    }

    /// Lists the readers again, as Refresh does; the chosen one stays chosen if it is still
    /// there, and the status says how many there are.
    pub(in crate::app) fn refresh_readers(&mut self) {
        self.list_readers_again(true);
    }

    /// Lists the readers again as the phones linked or left: the status says how many only when
    /// the list changed and nothing newer took the status meanwhile ("3 reader(s) found." came
    /// after the connection made at start, and after `--show card-info`'s "Card info read.").
    pub(in crate::app) fn readers_changed(&mut self) {
        self.list_readers_again(false);
    }

    fn list_readers_again(&mut self, asked: bool) {
        let before = self.reader_name();
        let status = self.status.clone();
        self.worker
            .call(list_readers, move |app: &mut ApduStudio, r| match r {
                Ok(l) => {
                    if let Some(e) = l.open_error {
                        app.status = format!(
                            "Can't reach the smart card service: {}",
                            card::error_text(e)
                        );
                        app.transcript.note(Level::Error, app.status.clone());
                        return;
                    }
                    let old = app.readers.clone();
                    let listed = app.apply_listing(l.readers);
                    let kept = app.readers.iter().position(|n| *n == before);
                    let fresh = app.phone.just_linked();
                    // The reader in use went (unplugged): its connection, or the wait for a
                    // card in it, goes with it, not to another reader.
                    if kept.is_none() && (app.card_open || app.waiting.is_some()) {
                        app.let_go();
                        // A phone's, when the person stopped listening for phones.
                        let why = if app.phone.paired_reader(&app.settings, &before)
                            && app.phones_listening().is_none()
                        {
                            ", as ApduStudio no longer listens for phones"
                        } else {
                            ""
                        };
                        app.transcript.note(
                            Level::Warning,
                            format!("{before} is no longer listed{why}: its connection is closed."),
                        );
                    }
                    if app.readers.is_empty() {
                        app.reader = None;
                        if listed {
                            let text = app.no_reader();
                            app.message(text);
                        }
                    } else {
                        app.reader = Some(kept.unwrap_or(0));
                        if asked || (app.readers != old && app.status == status) {
                            app.status = match app.readers.len() {
                                1 => "1 reader found.".to_string(),
                                n => format!("{n} readers found."),
                            };
                        }
                        // The reader chosen isn't there (a phone not linked, or a reader gone),
                        // and nothing uses it: a phone that just linked takes its place, as
                        // after pairing one.
                        let absent = kept.is_none() || app.phone.unlinked(&before);
                        let new = fresh
                            .iter()
                            .rev()
                            .find_map(|r| app.readers.iter().position(|n| n == r));
                        if let Some(i) =
                            new.filter(|_| absent && !app.card_open && app.waiting.is_none())
                        {
                            app.reader = Some(i);
                            app.status = if before.is_empty() || kept.is_none() {
                                format!("{} linked: it is the reader chosen now.", app.readers[i])
                            } else {
                                format!(
                                    "{} linked: it is the reader chosen now, as {before} isn't \
                                     linked.",
                                    app.readers[i]
                                )
                            };
                            // As choosing a reader is: the log keeps it once the status moves on.
                            let line = format!("Reader: {}, chosen as it linked\n", app.readers[i]);
                            app.log(&line);
                        }
                    }
                }
                Err(e) => app.reader_failed(&e),
            });
    }

    /// Closes the connection, or stops waiting for a card: the card is left as it is.
    pub(in crate::app) fn let_go(&mut self) {
        let open = self.card_open;
        self.closed();
        self.waiting = None;
        if open {
            self.worker.call(
                |d| {
                    if let Some(c) = d.card.take() {
                        let _ = c.disconnect(Disp::Leave);
                    }
                },
                |_: &mut ApduStudio, _| {},
            );
        }
    }

    /// Uses reader `choice`. A connection to another reader is closed first, and waiting for
    /// a card in it stops.
    pub(in crate::app) fn choose_reader(&mut self, choice: usize) {
        if self.reader != Some(choice) && (self.card_open || self.waiting.is_some()) {
            self.let_go();
        }
        self.reader = Some(choice);
        self.status = format!("Reader: {}", self.reader_name());
        let l = format!("{}\n", self.status);
        self.log(&l);
    }

    /// Takes a new reader list. False when the readers couldn't be listed (said, and noted).
    pub(in crate::app) fn apply_listing(
        &mut self,
        readers: Result<Vec<String>, Option<reader::Error>>,
    ) -> bool {
        self.readers.clear();
        self.service = !matches!(readers, Err(None));
        match readers {
            Ok(list) => {
                if list.len() > card::MAX_READERS {
                    // A message: the status is replaced by the selected reader right after.
                    self.message(format!(
                        "{} readers are connected: only the first {} are listed.",
                        list.len(),
                        card::MAX_READERS
                    ));
                }
                self.readers = list.into_iter().take(card::MAX_READERS).collect();
            }
            Err(None) | Err(Some(reader::Error::NoReadersAvailable)) => {}
            Err(Some(e)) => {
                self.message(format!("Can't list the readers: {}", card::error_text(e)));
                return false;
            }
        }
        true
    }

    pub(in crate::app) fn need_card(&mut self) -> bool {
        if !self.card_open {
            self.message(card::NO_CONNECTION);
            return false;
        }
        true
    }

    pub(in crate::app) fn do_connect(&mut self, share: Share, proto: Proto) {
        let Some(name) = self.reader.and_then(|i| self.readers.get(i)).cloned() else {
            if self.service {
                self.message("Choose a reader first.");
            } else {
                self.message(NO_SERVICE);
            }
            return;
        };
        if !self.service {
            self.message(NO_SERVICE);
            return;
        }
        self.waiting = None;
        let reader = name.clone();
        self.worker.call(
            move |d| connect(d, &reader, share, proto),
            move |app: &mut ApduStudio, r| app.connected(r, &name, share, proto),
        );
    }

    pub(super) fn connected(
        &mut self,
        r: Result<Connect, WorkerError>,
        name: &str,
        share: Share,
        proto: Proto,
    ) {
        match r {
            Err(e) => self.reader_failed(&e),
            Ok(Connect::NoService) => self.message(NO_SERVICE),
            // Reconnect, the card taken out again: the connection stays as it was, lost.
            Ok(Connect::Waiting) if self.card_open => {
                self.status = format!("The card isn't back in {name}: Reconnect once it is.");
            }
            Ok(Connect::Waiting) => {
                self.card_seen = false;
                self.last_presence_check = None;
                self.waiting = Some((share, proto));
                self.status = format!("Waiting for a card in {name}...");
            }
            Ok(Connect::Connected {
                elapsed,
                status,
                contactless,
            }) => {
                self.card_removed = false;
                self.phone_away = None;
                self.forget_events();
                let atr = status.as_ref().map(|s| s.atr.clone()).unwrap_or_default();
                let protocol = card::protocol_name(status.and_then(|s| s.protocol));
                self.card_open = true;
                self.transcript.note_connected(
                    format!(
                        "{}\nATR {}",
                        card::connection_text(name, share, &protocol),
                        hex(&atr)
                    ),
                    name,
                    atr.clone(),
                );
                self.card_info = Some(CardInfo {
                    share,
                    proto,
                    protocol,
                    atr,
                    contactless,
                });
                self.status = format!("Connected ({})", time_taken(elapsed));
                let l = format!(
                    "{}, ATR {}{}\n",
                    card::connection_text(
                        name,
                        share,
                        self.card_info
                            .as_ref()
                            .map_or("undefined", |c| c.protocol.as_str())
                    ),
                    scenario::hex_spaced(
                        &self
                            .card_info
                            .as_ref()
                            .map(|c| c.atr.clone())
                            .unwrap_or_default()
                    ),
                    self.timed(elapsed)
                );
                self.log(&l);
            }
            Ok(Connect::Failed(text)) => {
                // The previous connection, if any, was closed before connecting.
                self.closed();
                self.status = text;
                self.transcript
                    .note(Level::Error, format!("Connect failed: {}", self.status));
            }
        }
    }

    /// Stops waiting for a card.
    pub(in crate::app) fn cancel_waiting(&mut self) {
        if self.waiting.take().is_some() {
            self.status = "Stopped waiting for a card.".into();
        }
    }

    pub(in crate::app) fn do_disconnect(&mut self, mode: Disp) {
        if !self.card_open {
            self.message(card::NO_CONNECTION);
            return;
        }
        let (share, proto) = self
            .card_info
            .as_ref()
            .map_or((self.share, self.proto), |i| (i.share, i.proto));
        // A phone can't cut a card's power (phone link §10.2), and its disconnect with Reset
        // answers Ok whether or not it could reset: the window resets the card itself, then
        // leaves it, and says what became of it.
        let phone = self.phone.phones.has(&self.reader_name()) && mode != Disp::Leave;
        self.worker.call(
            move |d| {
                let Some(mut c) = d.card.take() else {
                    return Err(None);
                };
                let t = Instant::now();
                let instead = phone.then(|| reset_instead(c.as_mut(), share, proto));
                match c.disconnect(if phone { Disp::Leave } else { mode }) {
                    Ok(()) => Ok((t.elapsed(), instead)),
                    Err((c, e)) => {
                        // In the connection's own words when it has some (a phone's).
                        let text = card::link_error_text(c.as_ref(), e);
                        d.card = Some(c);
                        Err(Some(text))
                    }
                }
            },
            move |app: &mut ApduStudio, r| match r {
                Ok(Ok((elapsed, None))) => {
                    app.closed();
                    // The menu's words, not the code's.
                    let how = mode.label().to_lowercase();
                    app.transcript
                        .note(Level::Info, format!("Disconnected ({how})"));
                    app.status = format!("Disconnected ({})", time_taken(elapsed));
                    let l = format!("Disconnected ({how}){}\n", app.timed(elapsed));
                    app.log(&l);
                }
                Ok(Ok((elapsed, Some(instead)))) => {
                    app.closed();
                    let (level, text, status) = instead.told(mode);
                    app.transcript.note(level, text.clone());
                    app.status = format!("Disconnected ({}); {status}", time_taken(elapsed));
                    let l = format!("Disconnected{}\n{text}\n", app.timed(elapsed));
                    app.log(&l);
                }
                Ok(Err(Some(text))) => {
                    app.status = text;
                    app.transcript
                        .note(Level::Error, format!("Disconnect failed: {}", app.status));
                    // Closing: waiting longer wouldn't help; the window goes all the same.
                    if app.quitting.is_some() {
                        app.closed();
                    }
                }
                Ok(Err(None)) => {
                    app.closed();
                    app.message(card::NO_CONNECTION);
                }
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    /// Says what to do when `e` means the card was taken out or reset since the connection:
    /// every command fails until it connects again.
    pub(in crate::app) fn card_gone(&mut self, e: reader::Error) {
        if matches!(e, reader::Error::RemovedCard | reader::Error::ResetCard) {
            let reader = self.reader_name();
            self.end_allowances(&reader);
            // The button's word.
            self.message(
                "The card was removed or reset since the connection: put it back if it was \
                 taken out, then Reconnect.",
            );
        }
    }

    /// Watches the selected reader: asks the reader thread for its state every 250 ms while
    /// waiting for a card, else every 500 ms, and never while another job is out (a run's
    /// command included: a run looks between two of its commands, and while it waits on the
    /// person). A card put in or taken out
    /// is noted (`observed`); a state that can't be read (Windows' while a Direct connection
    /// holds the reader, a phone's while it isn't linked) tells nothing. A phone's connection
    /// is asked too whether its card is still there (`phone_held`). Returns true, while
    /// waiting, once a card was found.
    pub(in crate::app) fn watch_reader(&mut self) -> bool {
        if std::mem::take(&mut self.card_seen) {
            return true;
        }
        let every = if self.waiting.is_some() {
            WAIT_POLL
        } else {
            WATCH_POLL
        };
        let due = self
            .last_presence_check
            .is_none_or(|t| t.elapsed() >= every);
        let Some(name) = self.reader.and_then(|i| self.readers.get(i)).cloned() else {
            return false;
        };
        // Quiet: polling must not grey the controls each time. Only one poll is out at a time,
        // and none while a job is out: the person's, or a run's command.
        if due && self.service && !self.worker.has_pending() {
            self.last_presence_check = Some(Instant::now());
            let reader = name.clone();
            // A phone's connection knows whether its card is still the one (§8.2): asking it
            // sends nothing to the phone.
            let ask = self.card_open && !self.card_removed && self.phone.phones.has(&name);
            // The late answers to take: those of the commands the person stopped waiting for.
            let mine: Vec<Stall> = self
                .stalls
                .iter()
                .filter(|(_, mine)| *mine)
                .map(|(s, _)| s.clone())
                .collect();
            let look = self.worker.next_number();
            self.worker.call_quiet(
                move |d| {
                    // In one look: read apart, an answer that landed between the two reads
                    // was kept as a stall, its late answer dropped.
                    let (stalls, late) = d
                        .system
                        .as_mut()
                        .map(|s| s.look_at_stalls(&|s| mine.contains(s)))
                        .unwrap_or_default();
                    let st = d
                        .system
                        .as_mut()
                        .map(|s| s.reader_states(std::slice::from_ref(&reader)));
                    let st = match st {
                        Some(Err(e)) => Err(e),
                        st => Ok(st
                            .and_then(Result::ok)
                            .and_then(|st| st.into_iter().next())
                            .and_then(|r| {
                                reader::card_present(r.state).map(|p| (p, r.atr, r.events))
                            })),
                    };
                    let held = d.card.as_ref().filter(|_| ask).map(|c| match c.status() {
                        Ok(_) => Ok(()),
                        Err(e) => Err((e, c.explain(e).unwrap_or_else(|| card::error_text(e)))),
                    });
                    (st, stalls, late, held)
                },
                move |app: &mut ApduStudio, r| match r.map(|(st, stalls, late, held)| {
                    app.tell_stalls(stalls, late, look);
                    let checked = held
                        .as_ref()
                        .map(|h| h.as_ref().map_err(|(e, _)| *e).copied());
                    if app.card_open && app.reader_name() == name {
                        if let Some(held) = held {
                            app.phone_held(&name, held);
                        }
                    }
                    (st, checked)
                }) {
                    Ok((Ok(Some((present, atr, events))), _)) => {
                        app.observed(&name, present, atr, events)
                    }
                    Ok((Ok(None), checked)) if app.phone.phones.has(&name) => {
                        app.phone_not_there(&name, checked)
                    }
                    // Unplugged while the window waits for a card in it: the wait ends, else
                    // it would last until the person stops it, and the agent's calls with it.
                    Ok((
                        Err(reader::Error::UnknownReader | reader::Error::ReaderUnavailable),
                        _,
                    )) if app.waiting.is_some() && app.reader_name() == name => {
                        app.let_go();
                        app.status = format!("{name} is no longer there: no more waiting.");
                        app.transcript.note(Level::Warning, app.status.clone());
                    }
                    _ => {}
                },
            );
        }
        false
    }

    /// Tells what a look at the readers found of the commands ApduStudio stopped waiting for
    /// (`reader::stall`): a new one, which reader hasn't answered which command and what ends
    /// it; and one its reader answered at last, with the answer when the person stopped waiting
    /// for it (an agent's is told to the agent). `look` is the look's job's number.
    pub(in crate::app) fn tell_stalls(&mut self, now: Vec<Stall>, late: Vec<Late>, look: u64) {
        // The window's give-up, while the jobs it gave up may still leave a stall: a look sent
        // before the last of them ended may have run before its stall, and the next one tells
        // it. A command the reader thread started after the give-up was given up all the same.
        let gave_up = self.gave_up.map(|(when, from, last)| {
            let until = self.worker.given_up_ended().unwrap_or_else(Instant::now);
            (when, from, until, last)
        });
        if gave_up.is_some_and(|(.., last)| look > last) {
            self.gave_up = None;
        }
        #[cfg(test)]
        {
            let line =
                match gave_up {
                    Some((when, from, until, last)) => format!(
                    "look #{look} at {}: give-up {when:?} kept, from {} until {} (the jobs up to \
                     #{last}){}",
                    self.worker.at(Instant::now()),
                    self.worker.at(from),
                    self.worker.at(until),
                    if look > last { ", ended by this look" } else { "" }
                ),
                    None => format!(
                        "look #{look} at {}: no give-up kept",
                        self.worker.at(Instant::now())
                    ),
                };
            self.stall_log.push(line);
        }
        for (s, mine) in std::mem::take(&mut self.stalls) {
            if now.contains(&s) {
                self.stalls.push((s, mine));
                continue;
            }
            let text = match late.iter().find(|l| l.stall == s) {
                Some(l) => card::late_note(l),
                None => format!(
                    "{} answered at last {}, which ApduStudio had stopped waiting for: the \
                     reader is free again.",
                    s.reader, s.what
                ),
            };
            self.status = format!("{} is free again.", s.reader);
            self.transcript.note(Level::Info, text.clone());
            self.log(&format!("{text}\n"));
        }
        for s in now {
            if self.stalls.iter().any(|(t, _)| *t == s) {
                continue;
            }
            // The person's if its command was sent while the jobs given up were waiting; else
            // an agent's call stalled before or after.
            let when = gave_up
                .filter(|(_, from, until, _)| *from <= s.since && s.since <= *until)
                .map(|(when, ..)| when);
            #[cfg(test)]
            {
                let why = match gave_up {
                    None => "no give-up kept",
                    Some((_, from, _, _)) if s.since < from => {
                        "asked before the oldest job given up was sent"
                    }
                    Some((_, _, until, _)) if s.since > until => {
                        "asked after the last job given up ended"
                    }
                    Some(_) => "asked while the jobs given up ran",
                };
                let line = format!(
                    "  stall of {} asked {}: {} ({why})",
                    s.what,
                    self.worker.at(s.since),
                    when.unwrap_or("the agent's")
                );
                self.stall_log.push(line);
            }
            let text = format!(
                "{} Until then, what needs {} says it is busy; another reader can be used.",
                card::stall_note(&s, when.unwrap_or("when the agent's call was stopped")),
                s.reader
            );
            self.status = format!(
                "{} hasn't answered {}: take the card out, or unplug the reader, to end it.",
                s.reader, s.what
            );
            self.transcript.note(Level::Warning, text.clone());
            self.log(&format!("{text}\n"));
            self.stalls.push((s, when.is_some()));
        }
    }

    /// A run on a reader that hasn't answered a command ApduStudio stopped waiting for would
    /// only fail: says so, and true.
    pub(in crate::app) fn reader_busy(&mut self) -> bool {
        let name = self.reader_name();
        let Some((s, _)) = self.stalls.iter().find(|(s, _)| s.reader == name) else {
            return false;
        };
        let text = format!(
            "{name} is still busy: it hasn't answered {}, sent {} ago, which ApduStudio stopped \
             waiting for. Take the card out, or unplug the reader, to end it.",
            s.what,
            card::waited_text(s.since.elapsed())
        );
        self.message(text);
        true
    }

    /// What a look at the reader found. A change since the last look in the same reader is
    /// noted: a card put in (with its ATR, decoded in the detail) or taken out, or both when
    /// the reader counted cards in and out between two looks that found one; taking out the
    /// connected card loses the connection, and Reconnect is offered.
    pub(in crate::app) fn observed(
        &mut self,
        name: &str,
        present: bool,
        atr: Vec<u8>,
        events: u32,
    ) {
        let before = self.seen.replace((name.to_string(), present, Some(events)));
        self.card_seen = present && self.waiting.is_some();
        let Some((_, was, counted)) = before.filter(|(r, ..)| r == name) else {
            return;
        };
        if was && present && counted.is_some_and(|c| c != events) {
            // Taken out and put back (or another card laid) between the two looks.
            self.card_left(name);
            self.card_came(name, atr);
        } else if present && !was {
            self.card_came(name, atr);
        } else if was && !present {
            self.card_left(name);
        }
    }

    /// A look found a phone's reader not there: its link down, its app off the screen, its NFC
    /// off. The reader went from the PC, and its card with it (phone link §8.1): a card the
    /// last look saw is told removed, unless a connection to it waits for the phone
    /// (`phone_held`, which the same look asked first), and the next look that finds one tells
    /// it put in, as in a reader plugged in again, its count of cards from 0: otherwise a card
    /// that stayed on the phone while listening went off and on goes untold, where another
    /// relink tells it. The card a waiting connection finds again is the exception
    /// (`phone_held`). A connection's card is told removed only when the same look's check of
    /// the connection (`checked`) found its activation ended: the app that leaves the screen
    /// sends `card` `out` first (§8.2), and without the check that card was neither told
    /// removed nor its connection lost. A check that found the card still there (a link that
    /// dropped and came back between the look's two reads) tells nothing, and the card stays
    /// seen.
    pub(in crate::app) fn phone_not_there(
        &mut self,
        name: &str,
        checked: Option<Result<(), reader::Error>>,
    ) {
        use reader::Error::{NoSmartcard, RemovedCard, ResetCard};
        let had = self
            .seen
            .as_ref()
            .is_some_and(|(r, present, _)| r == name && *present);
        let connected = self.card_open && !self.card_removed;
        if connected && checked == Some(Ok(())) {
            // Its count of cards may have started again with the link: the next look starts
            // it again too.
            self.seen = Some((name.to_string(), true, None));
            return;
        }
        // No phone's check gives NoSmartcard yet; a card gone, it keeps a dead connection
        // from staying "Connected" if one ever does.
        let ended = matches!(checked, Some(Err(RemovedCard | ResetCard | NoSmartcard)));
        if had && (!connected || ended) {
            self.card_left(name);
        }
        self.seen = Some((name.to_string(), false, None));
    }

    /// The window connected again: the reader's count of cards may have moved with it (a
    /// reset), so the next look starts it again.
    pub(in crate::app) fn forget_events(&mut self) {
        if let Some((.., counted)) = self.seen.as_mut() {
            *counted = None;
        }
    }

    /// A card was put in `name`: noted with its ATR.
    fn card_came(&mut self, name: &str, atr: Vec<u8>) {
        let text = if atr.is_empty() {
            format!("Card inserted in {name}")
        } else {
            format!("Card inserted in {name}\nATR {}", hex(&atr))
        };
        let atrs = if atr.is_empty() {
            Vec::new()
        } else {
            vec![(name.to_string(), atr)]
        };
        self.transcript.note_atrs(Level::Info, text, atrs);
        if self.card_open && self.card_removed {
            self.status = format!("A card is in {name} again: Reconnect to use it.");
        }
    }

    /// The card was taken out of `name`: the connection to it, if any, is lost.
    fn card_left(&mut self, name: &str) {
        self.end_allowances(name);
        self.transcript
            .note(Level::Info, format!("Card removed from {name}"));
        if self.card_open {
            self.card_removed = true;
            self.status =
                "The card was removed: the connection is lost. Reconnect once a card is back."
                    .into();
        }
    }

    /// A phone's connection, by what it says of its card (phone link §8.2). While the phone
    /// isn't there (its link down, or its reader off) the connection waits: it goes on only if
    /// the phone comes back with the card still activated, and is lost when it comes back
    /// without it (taken away, or activated again, as when the app comes back to the screen,
    /// the commonest case with a phone). The count of cards gone starts again with each link:
    /// the next look starts it again too.
    fn phone_held(&mut self, name: &str, held: Result<(), (reader::Error, String)>) {
        use reader::Error::{NoSmartcard, ReaderUnavailable, RemovedCard, ResetCard};
        match held {
            Err((ReaderUnavailable, why)) if self.phone_away.is_none() => {
                let why = why.trim_end().trim_end_matches('.').to_string();
                self.forget_events();
                self.status = format!(
                    "{name} isn't there: the connection goes on only if it comes back with the \
                     card still activated."
                );
                let text = format!(
                    "The connection to {name} waits: {why}. It goes on only if the phone comes \
                     back with the card still activated, not once the card is activated again \
                     (as when the app comes back to the screen): Reconnect then."
                );
                self.transcript.note(Level::Info, text.clone());
                self.log(&format!("{text}\n"));
                self.phone_away = Some(why);
            }
            Ok(()) if self.phone_away.take().is_some() => {
                // The card was there all along, for the connection: not told put in again.
                self.seen = Some((name.to_string(), true, None));
                self.status = format!("{name} is back with the same card: the connection goes on.");
                let text = format!("{name} is back with the same card: the connection goes on.");
                self.transcript.note(Level::Info, text.clone());
                self.log(&format!("{text}\n"));
            }
            Err((RemovedCard | ResetCard | NoSmartcard, _)) if self.phone_away.take().is_some() => {
                self.end_allowances(name);
                self.card_removed = true;
                // A card the look finds is another activation: told put in.
                self.seen = Some((name.to_string(), false, None));
                self.status = format!(
                    "{name} is back without the connection's card: the connection is lost. \
                     Reconnect to use the card on it."
                );
                let text = format!(
                    "{name} is back, but not with the connection's card (taken away, or \
                     activated again): the connection is lost."
                );
                self.transcript.note(Level::Info, text.clone());
                self.log(&format!("{text}\n"));
            }
            _ => {}
        }
    }

    /// Connects again, the same way, after the connected card was taken out and put back.
    pub(in crate::app) fn do_reconnect(&mut self) {
        self.card_removed = false;
        self.phone_away = None;
        self.do_connect(self.share, self.proto);
    }

    /// Before a run (Run, F5), the window's connection as the reader thread finds it now, not
    /// as the last look left it: a look may not have run since the card changed, and a card
    /// laid again on a phone, or another put in its place, leaves the reader as full as it
    /// was. Lost (its card taken out, changed or activated again) with a card in the reader,
    /// it connects again as Reconnect does, the same way, and says so before the run's first
    /// line; with no card, the run doesn't start. Then `go`, with the card's ATR when it can
    /// be read. Only here, before the run's first command: a card lost during a run stops it,
    /// and a command sent alone (Send, Step) or an agent's keeps the error and Reconnect,
    /// since it may count on what the card held (an application selected, a sector
    /// authenticated).
    pub(in crate::app) fn before_run(
        &mut self,
        go: impl FnOnce(&mut ApduStudio, Option<Vec<u8>>) + 'static,
    ) {
        let name = self.reader_name();
        let (share, proto) = self
            .card_info
            .as_ref()
            .map_or((self.share, self.proto), |c| (c.share, c.proto));
        let lost = self.card_removed;
        let reader = name.clone();
        self.worker.call(
            move |d| fresh(d, &reader, share, proto, lost),
            move |app: &mut ApduStudio, r| match r {
                Err(e) => app.reader_failed(&e),
                Ok(Fresh::Holds(atr)) => go(app, atr),
                Ok(Fresh::NoCard) => app.no_card_to_run(&name),
                Ok(Fresh::Again(c)) => {
                    let atr = match &c {
                        Connect::Connected { status, .. } => {
                            Some(status.as_ref().map(|s| s.atr.clone()))
                        }
                        _ => None,
                    };
                    match atr {
                        Some(atr) => {
                            app.connected_again_to_run(&name, atr.as_deref());
                            app.connected(Ok(c), &name, share, proto);
                            go(app, atr);
                        }
                        // Says why; the run doesn't start.
                        None => app.connected(Ok(c), &name, share, proto),
                    }
                }
            },
        );
    }

    /// Run connected again (`before_run`): says it, and whether the card is another, before
    /// the connection's note gives its ATR. Allowances given to agents for the card end, as
    /// when a look finds it taken out.
    fn connected_again_to_run(&mut self, name: &str, atr: Option<&[u8]>) {
        self.end_allowances(name);
        let before = self.card_info.as_ref().map(|c| c.atr.as_slice());
        let which = match (before, atr) {
            (Some(b), Some(a)) if a == b => "a card with the same ATR as before",
            (Some(b), Some(_)) if !b.is_empty() => "another card: its ATR isn't the one before",
            _ => "the card there now",
        };
        let text = format!(
            "The connection to {name} was lost (its card taken out, changed or activated \
             again): Run connected again, the same way, before its first command, to {which}."
        );
        self.transcript.note(Level::Info, text.clone());
        self.log(&format!("{text}\n"));
    }

    /// Run found the connection lost and no card in the reader: the run doesn't start.
    fn no_card_to_run(&mut self, name: &str) {
        self.end_allowances(name);
        self.card_removed = true;
        let put = if self.phone.phones.has(name) {
            "Lay a card on the phone"
        } else {
            "Put a card in"
        };
        self.message(format!(
            "No card in {name}: the connection's card is gone, and the run didn't start. {put}, \
             then Run again."
        ));
    }

    /// Waiting for a card: connects once one is in the reader.
    pub(in crate::app) fn wait_for_card(&mut self) {
        let Some((share, proto)) = self.waiting else {
            return;
        };
        if self.watch_reader() {
            self.do_connect(share, proto);
        }
    }
}

/// What the window's Disconnect did with a phone's card, in place of Power down or Eject, which
/// a phone can't do (phone link §10.2), or for Reset, whose Ok from the phone doesn't say
/// whether it could. The person asked to clear the card's state: left as it was, a verified
/// PIN would stay verified for whoever connects next, an agent too.
#[derive(Debug, PartialEq)]
pub(in crate::app) enum Instead {
    /// The phone activated the card again.
    Reset,
    /// The connection's card had left the phone.
    Gone,
    /// The connection's card had been activated again since (another program's reset).
    WasReset,
    /// A Direct connection: no card of its own to reset.
    Direct,
    /// The reset failed (why), the link down say: the card was left as it was.
    Left(String),
}

impl Instead {
    /// The note's level and words, and the status bar's end, for the disposition asked.
    fn told(&self, asked: Disp) -> (Level, String, &'static str) {
        // The phone doesn't say whether the card lost its power (§10.2).
        const DROPS: &str = "which drops its selected application and what was verified (the \
                             phone doesn't say whether the card lost its power)";
        // Power down or Eject: what a phone can't do comes first, in the same sentence.
        const CANT: &str = "A phone can't cut a card's power, and";
        let either = |cant: String, alone: String| if asked == Disp::Reset { alone } else { cant };
        let (level, text, status) = match self {
            Instead::Reset if asked == Disp::Reset => (
                Level::Info,
                format!("Disconnected (reset): the phone activated the card again, {DROPS}."),
                "the card was activated again.",
            ),
            Instead::Reset => (
                Level::Info,
                format!(
                    "Disconnected. A phone can't cut a card's power: ApduStudio reset the card \
                     instead: the phone activated it again, {DROPS}."
                ),
                "the card was reset instead.",
            ),
            Instead::Gone => (
                Level::Info,
                either(
                    format!(
                        "Disconnected. {CANT} the card had already left the phone: nothing to \
                         reset."
                    ),
                    "Disconnected. The card had already left the phone: nothing to reset.".into(),
                ),
                "the card had left.",
            ),
            Instead::WasReset => (
                Level::Info,
                either(
                    format!(
                        "Disconnected. {CANT} the card had been activated again since the \
                         connection (a reset): nothing to reset."
                    ),
                    "Disconnected. The card had been activated again since the connection (a \
                     reset): nothing to reset."
                        .into(),
                ),
                "the card had been reset.",
            ),
            Instead::Direct => (
                Level::Info,
                either(
                    format!(
                        "Disconnected. {CANT} this Direct connection had no card of its own to \
                         reset."
                    ),
                    "Disconnected. This Direct connection had no card of its own to reset.".into(),
                ),
                "nothing to reset.",
            ),
            Instead::Left(why) => {
                let why = why.trim_end_matches('.');
                // What was verified stays until the card leaves the field.
                const AWAY: &str = "What was verified may still be: take the card away from the \
                                    phone, then lay it back.";
                (
                    Level::Warning,
                    either(
                        format!(
                            "Disconnected, leaving the card as it was. {CANT} resetting it \
                             failed: {why}. {AWAY}"
                        ),
                        format!(
                            "Disconnected, leaving the card as it was. Resetting it failed: \
                             {why}. {AWAY}"
                        ),
                    ),
                    "the card stays as it was.",
                )
            }
        };
        (level, text, status)
    }
}

/// Resets the connection's card on a phone, unless it had left the phone, had been activated
/// again since, or the connection is Direct. The reconnect, unlike a disconnect with Reset,
/// fails when it can't reset (the link down, say).
fn reset_instead(c: &mut dyn reader::CardLink, share: Share, proto: Proto) -> Instead {
    use reader::Error::{NoSmartcard, RemovedCard, ResetCard};
    if c.direct() {
        return Instead::Direct;
    }
    match c.status() {
        Err(RemovedCard | NoSmartcard) => return Instead::Gone,
        Err(ResetCard) => return Instead::WasReset,
        _ => {}
    }
    match c.reconnect(share, proto, Disp::Reset) {
        Ok(()) => Instead::Reset,
        Err(RemovedCard | NoSmartcard) => Instead::Gone,
        Err(e) => Instead::Left(card::link_error_text(&*c, e)),
    }
}

/// What Run finds of the window's connection before its first command (`before_run`).
enum Fresh {
    /// It holds, or what became of it can't be told (a phone that isn't there, a Direct
    /// connection): the run goes as it did. The card's ATR when it can be read.
    Holds(Option<Vec<u8>>),
    /// It was lost and a card is in the reader: connected again.
    Again(Connect),
    /// It was lost and the reader is empty.
    NoCard,
}

/// On the reader thread: what became of the window's connection, `lost` when a look found
/// its card taken out. A connection whose card was taken out, changed or reset (on a phone,
/// activated again) answers SCardStatus with SCARD_W_REMOVED_CARD or SCARD_W_RESET_CARD
/// (phone link §8.2): it connects again to the card in the reader, if there is one.
fn fresh(d: &mut Devices, name: &str, share: Share, proto: Proto, lost: bool) -> Fresh {
    use reader::Error::{NoSmartcard, RemovedCard, ResetCard};
    let status = d.card.as_ref().map(|c| c.status());
    let gone = lost || matches!(status, Some(Err(RemovedCard | ResetCard | NoSmartcard)));
    if !gone || share == Share::Direct {
        return Fresh::Holds(status.and_then(Result::ok).map(|s| s.atr));
    }
    let present = d
        .system
        .as_mut()
        .and_then(|s| s.reader_states(&[name.to_string()]).ok())
        .and_then(|st| st.into_iter().next())
        .and_then(|r| reader::card_present(r.state));
    match present {
        Some(true) => Fresh::Again(connect(d, name, share, proto)),
        Some(false) => Fresh::NoCard,
        // A reader whose state can't be read (a phone that isn't there): as it was.
        None => Fresh::Holds(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each way a phone's Disconnect ends is told in whole sentences, whether Reset was asked
    /// or Power down (what a phone can't do comes first then).
    #[test]
    fn a_phone_s_disconnect_is_told_in_whole_sentences() {
        let cases = [
            Instead::Reset,
            Instead::Gone,
            Instead::WasReset,
            Instead::Direct,
            Instead::Left("the link is down".into()),
        ];
        for asked in [Disp::Reset, Disp::PowerDown] {
            for i in &cases {
                let (_, text, _) = i.told(asked);
                for sentence in text.split(". ").skip(1) {
                    assert!(
                        sentence.starts_with(|c: char| c.is_ascii_uppercase()),
                        "{i:?} {asked:?}: {text}"
                    );
                }
                assert!(text.ends_with('.'), "{text}");
                assert_eq!(
                    text.contains("A phone can't cut a card's power"),
                    asked != Disp::Reset,
                    "{i:?} {asked:?}: {text}"
                );
            }
        }
        let told = |i: Instead, asked| i.told(asked).1;
        assert_eq!(
            told(Instead::Direct, Disp::Reset),
            "Disconnected. This Direct connection had no card of its own to reset."
        );
        assert_eq!(
            told(Instead::Left("the link is down.".into()), Disp::Reset),
            "Disconnected, leaving the card as it was. Resetting it failed: the link is down. \
             What was verified may still be: take the card away from the phone, then lay it back."
        );
        assert_eq!(
            told(Instead::WasReset, Disp::PowerDown),
            "Disconnected. A phone can't cut a card's power, and the card had been activated \
             again since the connection (a reset): nothing to reset."
        );
    }
}
