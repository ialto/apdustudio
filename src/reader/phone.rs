// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Android phones as contactless readers, linked over the local network
//! (`docs/studies/smartphone.md`): one more implementation of `CardSystem` and `CardLink`, so
//! that the runner, scripts, the agents' guard and approvals, the decoders and the log work
//! through a phone as through a PC/SC reader.
//!
//! - `link`: what a linked phone does for its reader (`PhoneLink`), whatever carries it;
//! - `simulated`: `--demo`'s phone, in process;
//! - `tls`: ApduStudio's certificate and the TLS 1.3 configurations, both ends pinned;
//! - `pairing`: the paired phones, and a pairing's offer (its QR code);
//! - `listener`: listening for phones, off until the person turns it on, local addresses only.
//!
//! The composite system (`opener`) lists the PC/SC readers, then the phones: the paired ones
//! while ApduStudio listens for phones (unavailable until they link), and `--demo`'s. Its
//! connections go through `stall`, as PC/SC's do. What a PC/SC service would say of a reader,
//! this module says: the errors as PC/SC names them, and words that help (`CardLink::explain`).

pub mod link;
pub mod listener;
pub mod pairing;
pub mod simulated;
pub mod tls;

use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{
    stale_context, stall, Attribute, CardLink, CardStatus, CardSystem, Disp, Error, Proto,
    Protocol, ReaderStatus, Share, State, Status, SystemOpener,
};
use link::{Command, Failure, Origin, PhoneLink, Words};
use tls::Fingerprint;

/// What serves a phone's connection once its handshake is done: the link's codec, which
/// speaks the protocol (`docs/phone-link.md`). None yet: until protocol version 1 is written,
/// the connection ends after the handshake.
pub fn serve() -> listener::Serve {
    listener::no_codec()
}

/// The reader's name for a phone: "Phone Pixel 6 (NFC)".
pub fn reader_name(device: &str) -> String {
    format!("Phone {} (NFC)", device.trim())
}

/// How long a phone lets the card take on a command (Android's `IsoDep.setTimeout`, which
/// bounds the whole command): long enough for the longest commands measured, 16 KB in 1.75 s.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// How long ApduStudio waits for the phone beyond the command's timeout before it gives up:
/// the network's share, which a pause on Wi-Fi took up to 0.2 s of.
pub const NETWORK_MARGIN: Duration = Duration::from_secs(5);

/// How long a reset (reader mode off and on) may take on the phone: the card was found again
/// 0.06 to 0.95 s later on the phones measured.
pub const RESET_WAIT: Duration = Duration::from_secs(5);

// ------------------------------------------------------------------------- the phones

/// The phones ApduStudio knows: the paired ones, listed while it listens for phones; the
/// linked ones, which answer; `--demo`'s simulated one, always listed. A cheap handle to shared
/// state: the reader thread's system, the window and the listener each hold one.
#[derive(Clone, Default)]
pub struct Phones(Arc<Mutex<Registry>>);

#[derive(Default)]
struct Registry {
    entries: Vec<Entry>,
    /// ApduStudio listens for phones: the paired ones are listed.
    listening: bool,
    /// Counts the changes (a phone linked or gone, paired or forgotten, the listener on or
    /// off), for the window to list the readers again.
    changes: u64,
    /// Called at each change: the window's repaint.
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

struct Entry {
    /// The reader's name.
    reader: String,
    /// The phone's name, as it gave it when paired.
    device: String,
    /// Its certificate's fingerprint; None for a simulated phone.
    fingerprint: Option<Fingerprint>,
    /// Linked: the phone answers through it.
    link: Option<Arc<dyn PhoneLink>>,
}

impl std::fmt::Debug for Phones {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = self.lock();
        f.debug_struct("Phones")
            .field(
                "readers",
                &r.entries.iter().map(|e| &e.reader).collect::<Vec<_>>(),
            )
            .field("listening", &r.listening)
            .finish()
    }
}

/// A phone as the Phones dialog and `apdustudio-cli phone list` show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub reader: String,
    pub device: String,
    pub fingerprint: Option<Fingerprint>,
    pub linked: bool,
}

impl Phones {
    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Calls `wake` at each change (the window: a repaint, to list the readers again).
    pub fn on_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.lock().wake = Some(Arc::new(wake));
    }

    /// Counts the changes so far.
    pub fn changes(&self) -> u64 {
        self.lock().changes
    }

    fn changed(mut r: MutexGuard<'_, Registry>) {
        r.changes += 1;
        let wake = r.wake.clone();
        drop(r);
        if let Some(w) = wake {
            w();
        }
    }

    /// The paired phones, as the settings keep them: listed while ApduStudio listens. A phone
    /// linked stays linked if it is still paired.
    pub fn set_paired(&self, paired: &[pairing::Paired]) {
        let mut r = self.lock();
        let mut old = std::mem::take(&mut r.entries);
        let mut entries: Vec<Entry> = paired
            .iter()
            .map(|p| {
                let link = old
                    .iter_mut()
                    .find(|e| e.fingerprint == Some(p.fingerprint))
                    .and_then(|e| e.link.take());
                Entry {
                    reader: reader_name(&p.device),
                    device: p.device.clone(),
                    fingerprint: Some(p.fingerprint),
                    link,
                }
            })
            .collect();
        // The simulated phones stay, after the paired ones.
        entries.extend(old.into_iter().filter(|e| e.fingerprint.is_none()));
        r.entries = entries;
        Self::changed(r);
    }

    /// Adds `--demo`'s simulated phone: always listed, always linked.
    pub fn add_simulated(&self, device: &str, link: Arc<dyn PhoneLink>) {
        let mut r = self.lock();
        r.entries.push(Entry {
            reader: reader_name(device),
            device: device.to_string(),
            fingerprint: None,
            link: Some(link),
        });
        Self::changed(r);
    }

    /// ApduStudio listens for phones (true), or stops: the paired phones are listed only
    /// meanwhile, and those linked are let go when it stops.
    pub fn set_listening(&self, on: bool) {
        let mut r = self.lock();
        r.listening = on;
        if !on {
            for e in r.entries.iter_mut().filter(|e| e.fingerprint.is_some()) {
                e.link = None;
            }
        }
        Self::changed(r);
    }

    pub fn listening(&self) -> bool {
        self.lock().listening
    }

    /// The paired phone with this fingerprint linked: it answers through `link`. False when no
    /// paired phone has this fingerprint.
    pub fn linked(&self, fingerprint: &Fingerprint, link: Arc<dyn PhoneLink>) -> bool {
        let mut r = self.lock();
        let Some(e) = r
            .entries
            .iter_mut()
            .find(|e| e.fingerprint.as_ref() == Some(fingerprint))
        else {
            return false;
        };
        e.link = Some(link);
        Self::changed(r);
        true
    }

    /// The phone with this fingerprint is gone (its link ended). A later link of the same phone
    /// isn't touched: only `link` is let go.
    pub fn gone(&self, fingerprint: &Fingerprint, link: &Arc<dyn PhoneLink>) {
        let mut r = self.lock();
        let Some(e) = r.entries.iter_mut().find(|e| {
            e.fingerprint.as_ref() == Some(fingerprint)
                && e.link.as_ref().is_some_and(|l| Arc::ptr_eq(l, link))
        }) else {
            return;
        };
        e.link = None;
        Self::changed(r);
    }

    /// The phones' readers listed now, in order.
    pub fn readers(&self) -> Vec<String> {
        let r = self.lock();
        r.entries
            .iter()
            .filter(|e| r.listening || e.link.is_some())
            .map(|e| e.reader.clone())
            .collect()
    }

    /// The phones as the Phones dialog shows them: the paired ones, then the simulated.
    pub fn shown(&self) -> Vec<Shown> {
        self.lock()
            .entries
            .iter()
            .map(|e| Shown {
                reader: e.reader.clone(),
                device: e.device.clone(),
                fingerprint: e.fingerprint,
                linked: e.link.is_some(),
            })
            .collect()
    }

    /// Whether a paired phone has this fingerprint.
    pub fn is_paired(&self, fingerprint: &Fingerprint) -> bool {
        self.lock()
            .entries
            .iter()
            .any(|e| e.fingerprint.as_ref() == Some(fingerprint))
    }

    /// Whether `reader` is one of the phones listed now.
    pub fn has(&self, reader: &str) -> bool {
        self.readers().iter().any(|r| r == reader)
    }

    /// The phone of a listed reader: Err(UnknownReader) when none is listed by that name.
    fn entry(&self, reader: &str) -> Result<(String, Option<Arc<dyn PhoneLink>>), Error> {
        let r = self.lock();
        r.entries
            .iter()
            .filter(|e| r.listening || e.link.is_some())
            .find(|e| e.reader == reader)
            .map(|e| (e.device.clone(), e.link.clone()))
            .ok_or(Error::UnknownReader)
    }

    /// A phone reader's state, as GetStatusChange gives a reader's: unavailable until the
    /// phone links, then empty or with a card.
    fn status(&self, reader: &str) -> Result<ReaderStatus, Error> {
        let (_, link) = self.entry(reader)?;
        let (state, atr) = match link.filter(|l| l.ended().is_none()) {
            None => (State::UNAVAILABLE, Vec::new()),
            Some(l) => match l.card().atr {
                Some(atr) => (State::PRESENT, atr),
                None => (State::EMPTY, Vec::new()),
            },
        };
        Ok(ReaderStatus {
            name: reader.to_string(),
            state,
            atr,
        })
    }
}

// ------------------------------------------------------------------- the composite

/// The system of `pcsc` (an opener that doesn't stall: `PcscSystem::raw_opener`), with the
/// phones after its readers; its connections stall as `stall` says. Without a phone listed, it
/// says what PC/SC says, errors included.
pub fn opener(pcsc: SystemOpener, phones: Phones) -> SystemOpener {
    let pcsc = Arc::new(Mutex::new(pcsc));
    stall::opener(Box::new(move || {
        let first = (pcsc.lock().unwrap_or_else(PoisonError::into_inner))();
        match first {
            Err(e) if phones.readers().is_empty() => Err(e),
            first => Ok(Box::new(WithPhones {
                open: pcsc.clone(),
                pcsc: first.ok(),
                phones: phones.clone(),
            }) as Box<dyn CardSystem>),
        }
    }))
}

/// The PC/SC readers, then the phones.
struct WithPhones {
    open: Arc<Mutex<SystemOpener>>,
    /// PC/SC's context; None while its service isn't running (Windows stops it when the last
    /// reader goes).
    pcsc: Option<Box<dyn CardSystem>>,
    phones: Phones,
}

impl WithPhones {
    /// PC/SC's context, opened again when it wasn't, or went stale.
    fn pcsc(&mut self) -> Result<&mut Box<dyn CardSystem>, Error> {
        if self.pcsc.is_none() {
            self.pcsc = Some((self.open.lock().unwrap_or_else(PoisonError::into_inner))()?);
        }
        Ok(self.pcsc.as_mut().expect("opened"))
    }

    /// PC/SC's readers; a stale context is opened again, once.
    fn pcsc_readers(&mut self) -> Result<Vec<String>, Error> {
        match self.pcsc()?.readers() {
            Err(e) if stale_context(e) => {
                self.pcsc = None;
                self.pcsc()?.readers()
            }
            r => r,
        }
    }
}

impl CardSystem for WithPhones {
    fn readers(&mut self) -> Result<Vec<String>, Error> {
        let phones = self.phones.readers();
        let pcsc = self.pcsc_readers();
        if phones.is_empty() {
            return pcsc;
        }
        // With a phone, PC/SC's service stopped or without readers is no error.
        let mut names = pcsc.unwrap_or_default();
        names.retain(|n| !phones.contains(n));
        names.extend(phones);
        Ok(names)
    }

    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        if names.len() > super::STATUS_BATCH {
            return Err(Error::InvalidValue);
        }
        let mut out: Vec<Option<ReaderStatus>> = vec![None; names.len()];
        let mut theirs = Vec::new();
        for (i, n) in names.iter().enumerate() {
            if self.phones.has(n) {
                out[i] = Some(self.phones.status(n)?);
            } else {
                theirs.push(n.clone());
            }
        }
        if !theirs.is_empty() {
            let mut states = self.pcsc()?.status_batch(&theirs)?.into_iter();
            for slot in out.iter_mut().filter(|s| s.is_none()) {
                *slot = states.next();
            }
        }
        Ok(out.into_iter().flatten().collect())
    }

    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error> {
        if self.phones.has(reader) {
            return PhoneCard::connect(&self.phones, reader, share);
        }
        self.pcsc()?.connect(reader, share, proto)
    }
}

// ------------------------------------------------------------------------ the card

/// A connection to the card on a phone, or to the phone itself (Direct).
struct PhoneCard {
    link: Arc<dyn PhoneLink>,
    device: String,
    direct: bool,
    /// The phone's count of cards come when this connection was made to its card; None for a
    /// Direct connection.
    arrivals: Option<u64>,
    /// The longest command that went through with this card on this phone: a long command
    /// that fails says it.
    longest: usize,
    /// The words for the last error, beyond the service's.
    said: RefCell<Option<(Error, String)>>,
}

/// What the words say when a phone's link ended without saying why.
const LINK_ENDED: &str = "The link with the phone ended";

impl PhoneCard {
    fn connect(phones: &Phones, reader: &str, share: Share) -> Result<Box<dyn CardLink>, Error> {
        let (device, link) = phones.entry(reader)?;
        // A paired phone that isn't linked: as a reader that isn't there.
        let link = link.ok_or(Error::ReaderUnavailable)?;
        if link.ended().is_some() {
            return Err(Error::ReaderUnavailable);
        }
        let direct = share == Share::Direct;
        let arrivals = if direct {
            None
        } else {
            let card = link.card();
            card.atr.as_ref().ok_or(Error::NoSmartcard)?;
            Some(card.arrivals)
        };
        Ok(Box::new(PhoneCard {
            link,
            device,
            direct,
            arrivals,
            longest: 0,
            said: RefCell::new(None),
        }))
    }

    /// Err(e), with words that help.
    fn fail<T>(&self, e: Error, words: impl Into<String>) -> Result<T, Error> {
        *self.said.borrow_mut() = Some((e, words.into()));
        Err(e)
    }

    /// Err when the link ended, or the card this connection was made to is gone.
    fn same_card(&self) -> Result<Vec<u8>, Error> {
        if let Some(why) = self.link.ended() {
            return self.fail(Error::ReaderUnavailable, ended_words(&why));
        }
        let card = self.link.card();
        match (card.atr, self.arrivals) {
            (Some(atr), Some(a)) if a == card.arrivals => Ok(atr),
            _ => self.fail(Error::RemovedCard, CARD_GONE),
        }
    }

    /// The error and words of a failure, for a command of `len` bytes.
    fn failed<T>(&self, f: Failure, len: usize, timeout: Duration) -> Result<T, Error> {
        let long = |what: &str| {
            if len > self.longest && self.longest > 0 {
                format!(
                    "{what} during a command of {len} bytes; commands of up to {} bytes went \
                     through with this card on this phone.",
                    self.longest
                )
            } else {
                String::new()
            }
        };
        match f {
            Failure::CardGone => {
                let l = long("The card was lost");
                self.fail(
                    Error::RemovedCard,
                    if l.is_empty() {
                        CARD_GONE.to_string()
                    } else {
                        format!("{l} {CARD_GONE}")
                    },
                )
            }
            Failure::NoCard => self.fail(Error::RemovedCard, CARD_GONE),
            Failure::Timeout => self.fail(
                Error::Timeout,
                format!(
                    "The card didn't answer within {} on the phone.",
                    crate::card::waited_text(timeout)
                ),
            ),
            Failure::Failed => {
                let l = long("The exchange failed");
                self.fail(
                    Error::CommDataLost,
                    if l.is_empty() {
                        "The phone couldn't exchange the command with the card, which is still \
                         there: send it again, or hold the card still."
                            .to_string()
                    } else {
                        l
                    },
                )
            }
            Failure::Unsupported => self.fail(
                Error::UnsupportedFeature,
                "The phone doesn't take this command.",
            ),
            Failure::Ended(why) => self.fail(Error::ReaderUnavailable, ended_words(&why)),
            Failure::NoAnswer => self.fail(
                Error::Timeout,
                format!(
                    "{} didn't answer within {}: is it still on the network, with ApduStudio \
                     for Android on its screen?",
                    self.device,
                    crate::card::waited_text(timeout + NETWORK_MARGIN)
                ),
            ),
        }
    }

    /// Reader mode off and on, on the phone; then the card found again is this connection's.
    fn reset(&mut self) -> Result<(), Error> {
        match self.link.reset(RESET_WAIT) {
            Ok(()) => Ok(()),
            Err(f) => self.failed(f, 0, RESET_WAIT),
        }
    }

    /// The card on the phone now becomes this connection's (Reconnect).
    fn take_card(&mut self) -> Result<(), Error> {
        let card = self.link.card();
        if card.atr.is_none() {
            return self.fail(
                Error::NoSmartcard,
                "No card is on the phone: lay one on it, then Reconnect.",
            );
        }
        self.arrivals = Some(card.arrivals);
        self.longest = 0;
        Ok(())
    }
}

const CARD_GONE: &str =
    "The phone lost the card. Hold it still against the back of the phone, then Reconnect.";

const NO_UNPOWER: &str = "A phone can't turn its NFC field off, so it can't unpower the card: \
    take the card away and lay it back, or choose Leave or Reset.";

fn ended_words(why: &str) -> String {
    if why.is_empty() {
        format!("{LINK_ENDED}.")
    } else {
        why.to_string()
    }
}

/// The words of a command for the phone's screen.
pub fn words(apdu: &[u8], by: Option<Origin>) -> Words {
    let guard = crate::mcp::guard::Guard::default();
    Words {
        name: crate::mcp::guard::name(crate::scenario::Target::Card, apdu),
        reads: guard.reading(crate::scenario::Target::Card, apdu).is_some(),
        by,
    }
}

impl CardLink for PhoneCard {
    fn status(&self) -> Result<CardStatus, Error> {
        if self.direct {
            if let Some(why) = self.link.ended() {
                return self.fail(Error::ReaderUnavailable, ended_words(&why));
            }
            return Ok(match self.link.card().atr {
                Some(atr) => CardStatus {
                    status: Status::PRESENT,
                    protocol: None,
                    atr,
                },
                None => CardStatus {
                    status: Status::ABSENT,
                    protocol: None,
                    atr: Vec::new(),
                },
            });
        }
        let atr = self.same_card()?;
        Ok(CardStatus {
            status: Status::PRESENT | Status::POWERED | Status::SPECIFIC,
            // ISO/IEC 14443-4 cards: T=1, as contactless PC/SC readers say.
            protocol: Some(Protocol::T1),
            atr,
        })
    }

    fn direct(&self) -> bool {
        self.direct
    }

    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        if self.direct {
            // card::transmit says why first.
            return Err(Error::ProtoMismatch);
        }
        self.same_card()?;
        let limits = self.link.limits();
        if apdu.len() > limits.max_command {
            return self.fail(
                Error::InvalidParameter,
                format!(
                    "This command has {} bytes; the phone sends {} at most.",
                    thousands(apdu.len()),
                    thousands(limits.max_command)
                ),
            );
        }
        if !limits.extended && crate::iso::parse_command(apdu).is_some_and(|c| c.extended) {
            return self.fail(
                Error::InvalidParameter,
                "This command is an extended APDU, which this phone doesn't send.",
            );
        }
        let command = Command {
            apdu: apdu.to_vec(),
            timeout: COMMAND_TIMEOUT,
            words: words(apdu, None),
        };
        match self
            .link
            .transmit(&command, COMMAND_TIMEOUT + NETWORK_MARGIN)
        {
            Ok(a) if a.bytes.len() > max_response => Err(Error::InsufficientBuffer),
            Ok(a) => {
                self.longest = self.longest.max(apdu.len());
                Ok(a.bytes)
            }
            Err(f) => self.failed(f, apdu.len(), COMMAND_TIMEOUT),
        }
    }

    fn control(&mut self, _code: u32, _data: &[u8], _max: usize) -> Result<Vec<u8>, Error> {
        self.fail(
            Error::UnsupportedFeature,
            "A phone takes no CCID escape command: those are a USB reader's own.",
        )
    }

    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
        match attr {
            // The phone's name, as a driver gives its model: text ending with a zero.
            Attribute::VendorIfdType => {
                let mut v = self.device.clone().into_bytes();
                v.push(0);
                Ok(v)
            }
            // The longest command (SCARD_ATTR_MAXINPUT), as a 32-bit number.
            Attribute::Maxinput => {
                let max = u32::try_from(self.link.limits().max_command).unwrap_or(u32::MAX);
                Ok(max.to_le_bytes().to_vec())
            }
            _ => Err(Error::UnsupportedFeature),
        }
    }

    fn disconnect(mut self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
        let r = match disp {
            // The app keeps the card connected: it keeps its selected application.
            Disp::Leave => Ok(()),
            Disp::Reset if self.direct || self.link.ended().is_some() => Ok(()),
            Disp::Reset => match self.reset() {
                // Nothing to reset: the card or the phone is gone.
                Err(Error::RemovedCard | Error::ReaderUnavailable) => Ok(()),
                r => r,
            },
            Disp::PowerDown => self.fail(Error::UnsupportedFeature, NO_UNPOWER),
            Disp::Eject => self.fail(
                Error::UnsupportedFeature,
                "A phone can't eject a card: choose Leave or Reset.",
            ),
        };
        r.map_err(|e| (self as Box<dyn CardLink>, e))
    }

    fn reconnect(&mut self, share: Share, _proto: Proto, disp: Disp) -> Result<(), Error> {
        if let Some(why) = self.link.ended() {
            return self.fail(Error::ReaderUnavailable, ended_words(&why));
        }
        match disp {
            Disp::Leave => {}
            Disp::Reset => self.reset()?,
            Disp::PowerDown => return self.fail(Error::UnsupportedFeature, NO_UNPOWER),
            Disp::Eject => {
                return self.fail(
                    Error::UnsupportedFeature,
                    "A phone can't eject a card: choose Leave or Reset.",
                )
            }
        }
        if share == Share::Direct {
            self.direct = true;
            self.arrivals = None;
            return Ok(());
        }
        self.take_card()?;
        self.direct = false;
        Ok(())
    }

    fn explain(&self, e: Error) -> Option<String> {
        match &*self.said.borrow() {
            Some((said, words)) if *said == e => Some(words.clone()),
            _ => None,
        }
    }
}

/// A count of bytes as the person reads it: "65,279".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests;
