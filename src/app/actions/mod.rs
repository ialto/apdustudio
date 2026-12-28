// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! What each control does: checks, then a job for the reader thread and what to do with its
//! answer. Answers go to the exchanges view, and their lines to the log file, laid out as in a
//! run's report (`runner`).

use std::time::{Duration, Instant};

use crate::app::transcript::{hex, Channel, Level, Verdict};
use crate::app::{ApduStudio, CardInfo, RowResult};

mod connection;
mod readings;
mod send;
use crate::card;
use crate::card::ExchangeError;
use crate::reader::stall::{Late, Stall};
use crate::reader::{self, CardStatus, Disp, Proto, Share, State};
use crate::runner::{self, time_taken, Mark};
use crate::scenario::{self, HexError, Target};
use crate::worker::{Devices, WorkerError};

/// What the reader thread found when asked for the reader list.
struct Listing {
    /// The service could not be opened (it wasn't open before).
    open_error: Option<reader::Error>,
    /// The readers, or why they couldn't be listed (None: no service to ask).
    readers: Result<Vec<String>, Option<reader::Error>>,
}

/// On the reader thread: opens the service if needed, then lists the readers. A context opened
/// before the service stopped is opened again, once.
fn list_readers(d: &mut Devices) -> Listing {
    let fresh = d.system.is_none();
    let open_error = if fresh { d.open().err() } else { None };
    let mut readers = match d.system.as_mut() {
        Some(s) => s.readers().map_err(Some),
        None => Err(None),
    };
    if let Err(Some(e)) = readers {
        if !fresh && reopen_after(d, e) {
            readers = d
                .system
                .as_mut()
                .expect("opened again")
                .readers()
                .map_err(Some);
        }
    }
    Listing {
        open_error,
        readers,
    }
}

/// After error `e` from a context opened earlier: a new context, when the old one went stale
/// (Windows stops its service when the last reader goes, and starts it again with the next).
/// True when there is a new one to try again with.
fn reopen_after(d: &mut Devices, e: reader::Error) -> bool {
    if !reader::stale_context(e) {
        return false;
    }
    d.system = None;
    d.open().is_ok()
}

/// How a Card Connect went.
enum Connect {
    NoService,
    /// The reader is empty: wait for a card.
    Waiting,
    Connected {
        elapsed: Duration,
        status: Option<CardStatus>,
        /// What the reader told of the card (`CardLink::contactless`), a phone's.
        contactless: Option<reader::Contactless>,
    },
    /// The error, in words.
    Failed(String),
}

/// On the reader thread: closes the previous connection and connects to the card in `name`.
fn connect(d: &mut Devices, name: &str, share: Share, proto: Proto) -> Connect {
    let Some(system) = d.system.as_mut() else {
        return Connect::NoService;
    };
    if share != Share::Direct {
        let empty = system
            .reader_states(&[name.to_string()])
            .map(|s| s.first().is_some_and(|r| r.state.contains(State::EMPTY)))
            .unwrap_or(false);
        if empty {
            return Connect::Waiting;
        }
    }
    if let Some(old) = d.card.take() {
        let _ = old.disconnect(Disp::Leave);
    }
    let Some(system) = d.system.as_mut() else {
        return Connect::NoService;
    };
    let t = Instant::now();
    let mut result = system.connect(name, share, proto);
    if let Err(e) = &result {
        if reopen_after(d, *e) {
            result = d
                .system
                .as_mut()
                .expect("opened again")
                .connect(name, share, proto);
        }
    }
    match result {
        Ok(c) => {
            let elapsed = t.elapsed();
            let status = c.status().ok();
            let contactless = c.contactless().ok().flatten();
            d.card = Some(c);
            d.escape = None;
            Connect::Connected {
                elapsed,
                status,
                contactless,
            }
        }
        Err(e) => Connect::Failed(match d.system.as_ref() {
            Some(s) => card::connect_error_text(s.as_ref(), name, e),
            None => card::error_text(e),
        }),
    }
}

const NO_SERVICE: &str = "The smart card service isn't running. Start it (on Windows, the Smart \
                          Card service; on Linux, pcscd), then Refresh.";
const NO_READER: &str = "No smart card reader found. Plug one in, then Refresh.";

impl ApduStudio {
    /// No reader is listed: `NO_READER`, and with phones paired while ApduStudio doesn't listen
    /// for them, the way to list theirs.
    pub(in crate::app) fn no_reader(&self) -> String {
        if self
            .phone
            .phones_paired_unheard(&self.settings, self.opts.demo)
        {
            format!(
                "{} Or, for a paired phone, turn listening for phones on in Phones...",
                NO_READER
            )
        } else {
            NO_READER.to_string()
        }
    }
}
/// How often the selected reader is looked at while waiting for a card, and otherwise.
pub(super) const WAIT_POLL: Duration = Duration::from_millis(250);
pub(super) const WATCH_POLL: Duration = Duration::from_millis(500);

/// The status word of an answer ("9000"), or "no SW" when it is shorter than two bytes.
pub(super) fn sw_text(resp: &[u8]) -> String {
    match resp {
        [.., a, b] => format!("{a:02X}{b:02X}"),
        _ => "no SW".into(),
    }
}
