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
                app.status = NO_READER.to_string();
            } else {
                // The reader of the last session, when it is there.
                let last = app.settings.last_reader.as_ref();
                let i = last.and_then(|r| app.readers.iter().position(|n| n == r));
                app.reader = Some(i.unwrap_or(0));
                app.status = format!("Reader: {}", app.reader_name());
                if app.opts.demo {
                    // The simulated card is always there: connect at once.
                    app.do_connect(app.share, app.proto);
                }
            }
        });
    }

    /// Lists the readers again; the chosen one stays chosen if it is still there.
    pub(in crate::app) fn refresh_readers(&mut self) {
        let before = self.reader_name();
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
                    let listed = app.apply_listing(l.readers);
                    let kept = app.readers.iter().position(|n| *n == before);
                    // The reader in use went (unplugged): its connection, or the wait for a
                    // card in it, goes with it, not to another reader.
                    if kept.is_none() && (app.card_open || app.waiting.is_some()) {
                        app.let_go();
                        app.transcript.note(
                            Level::Warning,
                            format!("{before} is no longer listed: its connection is closed."),
                        );
                    }
                    if app.readers.is_empty() {
                        app.reader = None;
                        if listed {
                            app.message(NO_READER);
                        }
                    } else {
                        app.reader = Some(kept.unwrap_or(0));
                        app.status = format!("{} reader(s) found.", app.readers.len());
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
            Ok(Connect::Connected { elapsed, status }) => {
                self.card_removed = false;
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
            Ok(Connect::Failed(e)) => {
                // The previous connection, if any, was closed before connecting.
                self.closed();
                self.status = card::error_text(e);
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
        self.worker.call(
            move |d| {
                let Some(c) = d.card.take() else {
                    return Err(None);
                };
                let t = Instant::now();
                match c.disconnect(mode) {
                    Ok(()) => Ok(t.elapsed()),
                    Err((c, e)) => {
                        d.card = Some(c);
                        Err(Some(e))
                    }
                }
            },
            move |app: &mut ApduStudio, r| match r {
                Ok(Ok(elapsed)) => {
                    app.closed();
                    app.transcript
                        .note(Level::Info, format!("Disconnected ({mode:?})"));
                    app.status = format!("Disconnected ({})", time_taken(elapsed));
                    let l = format!("Disconnected ({mode:?}){}\n", app.timed(elapsed));
                    app.log(&l);
                }
                Ok(Err(Some(e))) => {
                    app.status = card::error_text(e);
                    app.transcript
                        .note(Level::Error, format!("Disconnect failed: {}", app.status));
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
            self.message("The card was removed or reset since the connection: connect again.");
        }
    }

    /// Watches the selected reader: asks the reader thread for its state every 250 ms while
    /// waiting for a card, else every 500 ms, and never while another job is out (a run's
    /// command included: a run looks between two of its commands, and while it waits on the
    /// person). A card put in or taken out is noted (`observed`); a state that can't be read
    /// (Windows' while a Direct connection holds the reader) tells nothing. Returns true, while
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
                    let (stalls, late) = d
                        .system
                        .as_mut()
                        .map(|s| (s.stalls(), s.answered_late_of(&mine)))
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
                            .and_then(|r| reader::card_present(r.state).map(|p| (p, r.atr)))),
                    };
                    (st, stalls, late)
                },
                move |app: &mut ApduStudio, r| match r.map(|(st, stalls, late)| {
                    app.tell_stalls(stalls, late, look);
                    st
                }) {
                    Ok(Ok(Some((present, atr)))) => app.observed(&name, present, atr),
                    // Unplugged while the window waits for a card in it: the wait ends, else
                    // it would last until the person stops it, and the agent's calls with it.
                    Ok(Err(reader::Error::UnknownReader | reader::Error::ReaderUnavailable))
                        if app.waiting.is_some() && app.reader_name() == name =>
                    {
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
    /// noted: a card put in (with its ATR, decoded in the detail) or taken out; taking out the
    /// connected card loses the connection, and Reconnect is offered.
    pub(in crate::app) fn observed(&mut self, name: &str, present: bool, atr: Vec<u8>) {
        let before = self.seen.replace((name.to_string(), present));
        self.card_seen = present && self.waiting.is_some();
        let changed = before.is_some_and(|(r, p)| r == name && p != present);
        if !changed {
            return;
        }
        if present {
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
        } else {
            self.transcript
                .note(Level::Info, format!("Card removed from {name}"));
            if self.card_open {
                self.card_removed = true;
                self.status =
                    "The card was removed: the connection is lost. Reconnect once a card is back."
                        .into();
            }
        }
    }

    /// Connects again, the same way, after the connected card was taken out and put back.
    pub(in crate::app) fn do_reconnect(&mut self) {
        self.card_removed = false;
        self.do_connect(self.share, self.proto);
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
