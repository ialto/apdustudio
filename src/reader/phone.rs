// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Android phones as contactless readers, linked over the local network
//! (`docs/studies/smartphone.md`): one more implementation of `CardSystem` and `CardLink`, so
//! that the runner, scripts, the agents' guard and approvals, the decoders and the log work
//! through a phone as through a PC/SC reader.
//!
//! - `link`: what a linked phone does for its reader (`PhoneLink`), whatever carries it;
//! - `codec`: the link's messages, one JSON object a line, read strictly (`json`) and written
//!   in the link's form (`docs/phone-link.md`, §5 and §6);
//! - `connection`: the PC's end of a connection, from its first message to its close (§5.3);
//! - `simulated`: `--demo`'s phone, in process;
//! - `tls`: ApduStudio's certificate and the TLS 1.3 configurations, both ends pinned;
//! - `pairing`: the paired phones, and a pairing's offer (its QR code);
//! - `listener`: listening for phones, off until the person turns it on, local addresses only.
//!
//! The composite system (`opener`) lists the PC/SC readers, then the phones: the paired ones
//! while ApduStudio listens for phones (unavailable until they link), and `--demo`'s. Its
//! connections go through `stall`, as PC/SC's do. What a PC/SC service would say of a reader,
//! this module says: the errors as PC/SC names them, and words that help (`CardLink::explain`).

pub mod card_info;
pub mod codec;
pub mod connection;
pub mod interfaces;
mod json;
pub mod link;
pub mod listener;
pub mod pairing;
pub mod simulated;
pub mod tls;

use std::cell::RefCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{
    stale_context, stall, Attribute, CardLink, CardStatus, CardSystem, Clearance, Disp, Error,
    Proto, Protocol, ReaderStatus, Sender, Share, State, Status, Stopper, SystemOpener,
};
use link::{Activation, Command, Failure, Gone, Limits, PhoneLink, Stop, View, Words};
use tls::Fingerprint;

/// What serves a phone's connection once its handshake is done: the link's codec, which
/// speaks the protocol (`docs/phone-link.md`).
pub fn serve() -> listener::Serve {
    connection::serve()
}

/// The reader's name for a phone: "Phone Pixel 6 (NFC)". ApduStudio's own: a phone gives only
/// its name, cleaned (`clean_name`), and a PC/SC reader of the same name wins (`opener`). A
/// name the cleaning emptied is kept empty, or "(2)" beside another (`pairing::unique_name`):
/// its reader is "Phone (NFC)", "Phone (2) (NFC)". A phone whose model is "Phone" is
/// "Phone Phone (NFC)".
pub fn reader_name(device: &str) -> String {
    match device.trim() {
        "" => "Phone (NFC)".into(),
        device => format!("Phone {device} (NFC)"),
    }
}

/// A phone's name where it is shown alone (a list, a question, a message): a name the cleaning
/// emptied reads "Phone", "Phone (2)"..., its reader's name without " (NFC)". A model named
/// just "(2)" reads so too, as its reader is "Phone (2) (NFC)" as well.
pub fn shown_name(device: &str) -> String {
    match device.trim() {
        "" => "Phone".into(),
        device if numbered(device) => format!("Phone {device}"),
        device => device.into(),
    }
}

/// "(2)", "(3)"...: the names `pairing::unique_name` gives the emptied names after the first.
fn numbered(device: &str) -> bool {
    device
        .strip_prefix('(')
        .and_then(|n| n.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The most characters of a phone's name ApduStudio keeps.
pub const NAME_MAX: usize = 40;

/// A phone's name as ApduStudio keeps it: `clean_text`, at most `NAME_MAX` characters. Empty
/// when nothing is left: `reader_name` and `shown_name` say "Phone" for it.
pub fn clean_name(name: &str) -> String {
    clean_text(name, NAME_MAX)
}

/// A text a phone sent (its name, its words) as ApduStudio shows it, in the window, the log,
/// `--json` and the agents' answers: on one line, at most `max` characters (code points). A
/// run of control characters and spaces (Unicode's Cc, Zs, Zl and Zp: a tab, a line feed, a
/// no-break space, a line separator) between two kept characters becomes one space, none at
/// either end. The characters that show nothing or carry what a person can't check go, with no
/// space left: format (Cf: the bidirectional controls, which could make the text read as
/// another, the zero-width ones, the tags), unassigned (Cn) and private-use (Co) ones; Rust's
/// strings hold no surrogate (Cs). A diacritic on one already there goes too.
pub fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    let (mut count, mut space) = (0, false);
    // A diacritic already on the last character: another is dropped, so marks don't stack
    // over the lines around.
    let mut marked = true;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            space = count > 0;
            continue;
        }
        if invisible(c) || hidden(c) {
            continue;
        }
        if diacritic(c) {
            if std::mem::replace(&mut marked, true) || space {
                continue;
            }
        } else {
            marked = false;
        }
        if count + usize::from(space) >= max {
            break;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
            count += 1;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// The combining diacritical marks that stack over a character: Unicode's blocks of them
/// (U+0300-036F, U+1AB0-1AFF, U+1DC0-1DFF, U+20D0-20FF, U+FE20-FE2F). A script's own marks,
/// a Devanagari vowel sign for one, aren't among them: they follow their script's rules.
fn diacritic(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}')
}

/// The characters that show nothing a person can check, or carry text only a program reads:
/// Unicode's format characters (Cf: the bidirectional controls, the tag characters U+E0001
/// and U+E0020-E007F among them), the unassigned (Cn) and the private-use ones (Co).
fn hidden(c: char) -> bool {
    use unicode_general_category::{get_general_category, GeneralCategory as G};
    matches!(
        get_general_category(c),
        G::Format | G::Unassigned | G::PrivateUse
    )
}

/// The format characters that show nothing, or change the direction of the text around them:
/// Unicode's bidirectional controls and marks, zero-width characters, the byte order mark,
/// variation selectors, tags, and the fillers and interlinear marks.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
}

/// How long the card may take on a command, by default (§9.3): the phone's NFC timeout adds
/// the transfer's time (`link::nfc_timeout`).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// How long ApduStudio waits for the phone's response beyond the NFC timeout before it ends
/// the link (§9.3): the network's share, which a pause on Wi-Fi took up to 0.2 s of.
pub const NETWORK_MARGIN: Duration = Duration::from_secs(5);

/// How long ApduStudio waits for a reset's response before it ends the link (§9.3): the phone
/// answers within 10 s (§10.2), and the network has 5 s.
pub const RESET_WAIT: Duration = Duration::from_secs(15);

/// How long a call waits beyond the link's own deadline, for the link to say it ended.
const LATE: Duration = Duration::from_secs(1);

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
    /// The time the card has for each command, from the settings (§9.3); None:
    /// `COMMAND_TIMEOUT`.
    timeout: Option<Duration>,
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

    /// Forgets the paired phone `fingerprint` here at once, whatever the settings can be
    /// changed to: it is no longer a reader (§4.4). Whether it was paired.
    pub fn forget(&self, fingerprint: &Fingerprint) -> bool {
        let mut r = self.lock();
        let before = r.entries.len();
        r.entries
            .retain(|e| e.fingerprint.as_ref() != Some(fingerprint));
        let gone = r.entries.len() != before;
        if gone {
            Self::changed(r);
        }
        gone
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

    /// The time the card has for each command, from the settings (§9.3); None:
    /// `COMMAND_TIMEOUT`. A command's caller may give it less (`Sender::within`).
    pub fn set_timeout(&self, timeout: Option<Duration>) {
        self.lock().timeout = timeout;
    }

    /// The time the card has for each command, unless its caller gives it less.
    pub fn timeout(&self) -> Duration {
        self.lock().timeout.unwrap_or(COMMAND_TIMEOUT)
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

    /// The name the paired phone with this fingerprint is kept by; None for a phone that
    /// isn't paired.
    pub fn device(&self, fingerprint: &Fingerprint) -> Option<String> {
        self.lock()
            .entries
            .iter()
            .find(|e| e.fingerprint.as_ref() == Some(fingerprint))
            .map(|e| e.device.clone())
    }

    /// Whether a paired phone has this fingerprint.
    pub fn is_paired(&self, fingerprint: &Fingerprint) -> bool {
        self.lock()
            .entries
            .iter()
            .any(|e| e.fingerprint.as_ref() == Some(fingerprint))
    }

    /// The number of the card activated on the phone of `reader` now (§8.2): another number,
    /// another card laid, or the same activated again. None for a reader that isn't a linked
    /// phone's, or holds no card.
    pub fn activation(&self, reader: &str) -> Option<u64> {
        let (_, link) = self.entry(reader).ok()?;
        link.filter(|l| l.ended().is_none())
            .and_then(|l| l.view().card)
            .map(|a| a.number)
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
            .map(|e| (shown_name(&e.device), e.link.clone()))
            .ok_or(Error::UnknownReader)
    }

    /// The phone of `reader`'s link, with its reader ready; otherwise why not, as §8.1 says:
    /// `SCARD_E_READER_UNAVAILABLE` and its words.
    fn why_not(&self, reader: &str) -> Result<(Arc<dyn PhoneLink>, View), (Error, String)> {
        let (device, link) = self.entry(reader).map_err(|e| (e, String::new()))?;
        let unavailable = |words: String| (Error::ReaderUnavailable, words);
        let not_linked = || {
            unavailable(format!(
                "Phone {device} isn't linked: open ApduStudio for Android on it."
            ))
        };
        let link = link.ok_or_else(not_linked)?;
        // A link that ended says why, when it knows: the person at the phone stopped it.
        match link.ended() {
            Some(why) if !why.is_empty() => return Err(unavailable(why)),
            Some(_) => return Err(not_linked()),
            None => {}
        }
        let view = link.view();
        match view.reader {
            // Linked, its reader's state not told yet.
            None => Err(not_linked()),
            Some(r) => match r.unavailable() {
                Some(words) => Err(unavailable(words.into())),
                None => Ok((link, view)),
            },
        }
    }

    /// The phone of `reader`'s link, while the link is up, whatever its reader's state.
    fn current_link(&self, reader: &str) -> Option<Arc<dyn PhoneLink>> {
        let (_, link) = self.entry(reader).ok()?;
        link.filter(|l| l.ended().is_none())
    }

    /// Card info for a phone's reader (§6.1, `card`): what the phone told of the card it
    /// activated, decoded, or why there is none to tell. None for a reader that isn't a phone's.
    pub fn card_info(&self, reader: &str) -> Option<super::Info> {
        if !self.has(reader) {
            return None;
        }
        let said = super::Info::said;
        Some(match self.why_not(reader) {
            Err((_, words)) if !words.is_empty() => said(format!("Card info, {reader}: {words}")),
            Err((e, _)) => said(format!(
                "Card info, {reader}: {}",
                crate::card::error_text(e)
            )),
            Ok((_, view)) => match view.card {
                None => said(format!("Card info, {reader}: no card is on the phone.")),
                Some(a) => card_info::info(reader, &a),
            },
        })
    }

    /// What the phone of `reader` told of the card activated on it now (§6.1, `card`); None for
    /// a reader that isn't a phone's, with no card, or while the phone isn't there.
    /// In words, the state of a listed phone's reader that has no card state to give: "paired,
    /// not linked", or linked and why its reader isn't ready. None for a reader that isn't a
    /// listed phone's, or one ready.
    pub fn state_note(&self, reader: &str) -> Option<String> {
        let (_, link) = self.entry(reader).ok()?;
        let Some(link) = link.filter(|l| l.ended().is_none()) else {
            return Some("paired, not linked".into());
        };
        match link.view().reader {
            None => Some("linked, its reader not told yet".into()),
            Some(r) => r.unavailable().map(|w| format!("linked, not ready. {w}")),
        }
    }

    /// The paired phones the readers leave out, ApduStudio not listening for them.
    pub fn unlisted(&self) -> usize {
        let r = self.lock();
        if r.listening {
            return 0;
        }
        r.entries
            .iter()
            .filter(|e| e.fingerprint.is_some() && e.link.is_none())
            .count()
    }

    pub fn contactless(&self, reader: &str) -> Option<super::Contactless> {
        if !self.has(reader) {
            return None;
        }
        let (_, view) = self.why_not(reader).ok()?;
        view.card.as_ref().and_then(contactless_of)
    }

    /// What connecting to `reader` gave, in words: §8.1's for a phone reader; None for
    /// another reader, or an error these words don't cover.
    pub fn explain(&self, reader: &str, e: Error) -> Option<String> {
        match (self.why_not(reader), e) {
            (Err((said, words)), e) if said == e && !words.is_empty() => Some(words),
            (Ok(_), Error::NoSmartcard) => {
                Some("No card is on the phone: lay one on it, then Reconnect.".into())
            }
            _ => None,
        }
    }

    /// A phone reader's state, as GetStatusChange gives a reader's (§8.1): unavailable until
    /// the phone links and while its reader isn't ready; then empty, or with a card and its
    /// ATR, an ISO-DEP card or a storage card alike.
    fn status(&self, reader: &str) -> Result<ReaderStatus, Error> {
        let (state, atr, events) = match self.why_not(reader) {
            Err((Error::ReaderUnavailable, _)) => (State::UNAVAILABLE, Vec::new(), 0),
            Err((e, _)) => return Err(e),
            Ok((_, view)) => match view.card {
                None => (State::EMPTY, Vec::new(), view.left),
                Some(a) => (State::PRESENT, a.atr, view.left),
            },
        };
        Ok(ReaderStatus {
            name: reader.to_string(),
            state,
            atr,
            events,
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
        // With a phone, PC/SC's service stopped or without readers is no error. A PC/SC
        // reader keeps its name: a phone of the same name isn't listed.
        let mut names = pcsc.unwrap_or_default();
        let phones: Vec<String> = phones.into_iter().filter(|p| !names.contains(p)).collect();
        names.extend(phones);
        Ok(names)
    }

    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        if names.len() > super::STATUS_BATCH {
            return Err(Error::InvalidValue);
        }
        let mut out: Vec<Option<ReaderStatus>> = vec![None; names.len()];
        let mut theirs = Vec::new();
        let ours = self.ours(names);
        for (i, n) in names.iter().enumerate() {
            if ours.contains(n) {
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
        if !self.ours(&[reader.to_string()]).is_empty() {
            return PhoneCard::connect(&self.phones, reader, share, proto);
        }
        self.pcsc()?.connect(reader, share, proto)
    }

    fn explain_connect(&self, reader: &str, e: Error) -> Option<String> {
        self.phones.explain(reader, e)
    }

    fn card_info(&self, reader: &str) -> Option<super::Info> {
        self.phones.card_info(reader)
    }

    fn contactless(&self, reader: &str) -> Option<super::Contactless> {
        self.phones.contactless(reader)
    }

    fn state_note(&self, reader: &str) -> Option<String> {
        self.phones.state_note(reader)
    }

    fn unlisted_phones(&self) -> usize {
        self.phones.unlisted()
    }
}

impl WithPhones {
    /// Those of `names` that are phones' readers: a PC/SC reader of the same name is PC/SC's.
    fn ours(&mut self, names: &[String]) -> Vec<String> {
        let phones: Vec<String> = names
            .iter()
            .filter(|n| self.phones.has(n))
            .cloned()
            .collect();
        if phones.is_empty() {
            return phones;
        }
        let pcsc = self.pcsc_readers().unwrap_or_default();
        phones.into_iter().filter(|n| !pcsc.contains(n)).collect()
    }
}

// ------------------------------------------------------------------------ the card

/// A connection to the card on a phone, or to the phone itself (Direct). It is bound to the
/// activation that was current when it was made, or last reconnected (§8.2): it goes through
/// the phone's link of the moment, so that a link that ends and starts again with the same
/// card leaves it working.
struct PhoneCard {
    phones: Phones,
    /// The reader's name.
    reader: String,
    /// The phone's name, shown alone.
    device: String,
    direct: bool,
    /// The activation this connection is bound to; None for a Direct connection.
    bound: Option<u64>,
    /// The longest command that went through with this card on this phone, with the card's
    /// UID: a long command that fails says it (§9.2).
    longest: (Vec<u8>, usize),
    /// The words for the last error, beyond the service's.
    said: RefCell<Option<(Error, String)>>,
    /// The stop of its call in flight (§9.4).
    stop: Stop,
    /// Who sends the next commands, and their exchange's number (§9.5).
    sender: Option<Sender>,
    /// The phone's measure of the last command's exchange with the card (`us`, §6), None when
    /// it failed.
    measured: Option<Duration>,
}

/// Stops a phone card's command in flight: the phone is sent `cancel` (§9.4).
struct CardStop {
    phones: Phones,
    reader: String,
    stop: Stop,
}

impl Stopper for CardStop {
    fn stop(&self) -> Duration {
        self.stop.ask();
        match self.phones.why_not(&self.reader) {
            Ok((link, _)) => link.cancel(&self.stop),
            Err(_) => Duration::ZERO,
        }
    }

    fn over(&self) {
        self.stop.clear();
    }
}

impl PhoneCard {
    fn connect(
        phones: &Phones,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error> {
        let (device, _) = phones.entry(reader)?;
        let mut card = PhoneCard {
            phones: phones.clone(),
            reader: reader.to_string(),
            device,
            direct: share == Share::Direct,
            bound: None,
            longest: (Vec::new(), 0),
            said: RefCell::new(None),
            stop: Stop::default(),
            sender: None,
            measured: None,
        };
        card.link()?;
        if !card.direct {
            card.take_card(proto)?;
        }
        Ok(Box::new(card))
    }

    /// Err(e), with words that help.
    fn fail<T>(&self, e: Error, words: impl Into<String>) -> Result<T, Error> {
        *self.said.borrow_mut() = Some((e, words.into()));
        Err(e)
    }

    /// The phone's link now, with its reader ready: `SCARD_E_READER_UNAVAILABLE` otherwise,
    /// with §8.1's words.
    fn link(&self) -> Result<(Arc<dyn PhoneLink>, View), Error> {
        match self.phones.why_not(&self.reader) {
            Ok(linked) => Ok(linked),
            Err((e, words)) => self.fail(e, words),
        }
    }

    /// The activation this connection is bound to, when it is the current one:
    /// `SCARD_W_REMOVED_CARD` or `SCARD_W_RESET_CARD` otherwise, as it ended (§8.2). While the
    /// phone is linked, an activation that ended says so whatever the phone's reader is now:
    /// the phone tells the card `out` before its reader goes `away` or `nfc_off` (the
    /// transcript reader-states); with no link, the reader is unavailable.
    fn same_card(&self) -> Result<Bound, Error> {
        if let (Some(bound), Some(link)) = (self.bound, self.phones.current_link(&self.reader)) {
            let view = link.view();
            if view.reader.is_some() && view.card.as_ref().is_none_or(|a| a.number != bound) {
                return self.card_gone(link.gone(bound));
            }
        }
        let (link, view) = self.link()?;
        let Some(bound) = self.bound else {
            return self.fail(Error::RemovedCard, CARD_LEFT);
        };
        match view.card {
            Some(Activation {
                number,
                atr,
                limits,
                max_frame,
                uid,
                facts,
            }) if number == bound => Ok(Bound {
                link,
                number,
                limits,
                storage: max_frame.is_some(),
                atr,
                uid,
                facts,
            }),
            _ => self.card_gone(link.gone(bound)),
        }
    }

    /// The error of a connection whose activation ended `how` (§8.2).
    fn card_gone<T>(&self, how: Gone) -> Result<T, Error> {
        match how {
            Gone::Removed => self.fail(Error::RemovedCard, CARD_LEFT),
            Gone::Reset => self.fail(
                Error::ResetCard,
                "The phone activated the card again: Reconnect.",
            ),
        }
    }

    /// The error and words of a failure (§10.1), for a command of `len` bytes.
    fn failed<T>(&self, f: Failure, len: usize, timeout: Duration) -> Result<T, Error> {
        // A long command that failed says what went through (§9.2).
        let longest = self.longest.1;
        let long = |what: &str, then: &str| {
            if len > longest && longest > 0 {
                format!(
                    "{what} during a {}-byte command; commands of up to {} bytes went through \
                     with this card on this phone. {then}",
                    thousands(len),
                    thousands(longest)
                )
            } else {
                then.to_string()
            }
        };
        match f {
            Failure::Lost => self.fail(
                Error::RemovedCard,
                long(
                    "The card was lost",
                    "The phone lost the card. Hold it still against the back of the phone, \
                     then Reconnect.",
                ),
            ),
            Failure::Timeout(None) => self.fail(
                Error::Timeout,
                format!(
                    "The card didn't answer within the {} allowed it, and the phone lost it; it \
                     is looking for it again. Reconnect once it is found.",
                    crate::card::waited_text(timeout)
                ),
            ),
            // The phone gave a reading command less time after a failed one (§9.3).
            Failure::Timeout(Some(used)) => self.fail(
                Error::Timeout,
                format!(
                    "The card didn't answer within {} s, which the phone shortened after a \
                     failed command, and was lost; the phone is looking for it again. Reconnect \
                     once it is found.",
                    seconds(used)
                ),
            ),
            Failure::Failed => self.fail(
                Error::CommDataLost,
                long(
                    "The command failed",
                    "The command failed on its way to or from the card; the phone still saw the \
                     card. If it moved, hold it still against the back of the phone.",
                ),
            ),
            Failure::CardGone => self.fail(Error::RemovedCard, CARD_LEFT),
            Failure::NotFoundAgain => self.fail(
                Error::NoSmartcard,
                "The card wasn't found again after the reset: lay it back on the phone.",
            ),
            Failure::TooLong => self.fail(
                Error::InvalidParameter,
                format!(
                    "The phone found this {}-byte command too long for this card.",
                    thousands(len)
                ),
            ),
            Failure::Cancelled => {
                self.fail(Error::Cancelled, "Stopped before it reached the card.")
            }
            Failure::Interrupted => self.fail(
                Error::Cancelled,
                "Stopped while the card had it: whether the card received it isn't known. \
                 Reconnect to go on.",
            ),
            Failure::NfcStuck => self.fail(Error::ReaderUnavailable, link::NFC_STUCK),
            Failure::NoResponse => self.fail(
                Error::Timeout,
                "The phone didn't answer in time; ApduStudio ended the link.",
            ),
            Failure::Ended => self.fail(
                Error::ReaderUnavailable,
                "The link to the phone ended during this command: whether the card received it \
                 isn't known. ApduStudio didn't send it again.",
            ),
            Failure::StoppedOnPhone => self.fail(
                Error::Cancelled,
                "The person at the phone stopped the link during this command.",
            ),
            Failure::NotLinked => self.fail(
                Error::ReaderUnavailable,
                format!(
                    "Phone {} isn't linked: open ApduStudio for Android on it.",
                    self.device
                ),
            ),
        }
    }

    /// Reset (§10.2): the phone activates the card again; the connection is bound to the
    /// activation the reset brought.
    fn reset(&mut self) -> Result<(), Error> {
        let Bound { link, number, .. } = self.same_card()?;
        match link.reset(number, RESET_WAIT + LATE) {
            Ok(next) => {
                self.bound = Some(next);
                Ok(())
            }
            Err(f) => self.failed(f, 0, RESET_WAIT),
        }
    }

    /// The activation now becomes this connection's (§8.2): an ISO-DEP card or a storage card,
    /// over T=1.
    fn take_card(&mut self, proto: Proto) -> Result<(), Error> {
        let (_, view) = self.link()?;
        match view.card {
            None => self.fail(
                Error::NoSmartcard,
                "No card is on the phone: lay one on it, then Reconnect.",
            ),
            Some(_) if proto == Proto::T0 => self.fail(
                Error::ProtoMismatch,
                "A phone reader speaks T=1 only, as contactless cards do.",
            ),
            Some(a) => {
                self.bound = Some(a.number);
                Ok(())
            }
        }
    }
}

/// The activation a connection is bound to, current: the link it goes through, and the card.
struct Bound {
    link: Arc<dyn PhoneLink>,
    number: u64,
    limits: Limits,
    /// A storage card's: the phone takes its commands for it (§9.2).
    storage: bool,
    atr: Vec<u8>,
    uid: Vec<u8>,
    /// What the phone told of the card as it found it (§6.1).
    facts: Option<Box<link::Facts>>,
}

/// What the phone told of the card of activation `a` (§6.1, `card`), as a reader tells it
/// (`Contactless`); None from a phone that tells none of it (a test's).
fn contactless_of(a: &Activation) -> Option<super::Contactless> {
    a.facts.as_ref().map(|f| super::Contactless {
        facts: (**f).clone(),
        storage: a.max_frame.is_some(),
    })
}

/// What a card that left says (§10.1).
const CARD_LEFT: &str = "The card left the phone (and may have come back): Reconnect.";

/// What an escape command to a phone gives (§10.1).
const NO_ESCAPE: &str = "A phone reader takes no escape commands.";

/// What Unpower and Eject give (§10.2).
const NO_UNPOWER: &str =
    "A phone can't cut a card's power: take the card away from the phone, then lay it back.";

/// How long the PC waits for the phone's answer to a command: the NFC timeout, then its own
/// deadline's 5 s (§9.3), and a moment for the link to say it ended.
fn command_wait(command: &Command) -> Duration {
    link::nfc_timeout(&command.apdu, command.timeout) + NETWORK_MARGIN + LATE
}

/// The words of a command for the phone's screen, `by` who sends it (§9.5): whether it reads
/// and whether the person approved it, as the guard of an agent's call decided. A command
/// that reads by ISO/IEC 7816-4 or PC/SC reads whoever sends it: the GET RESPONSE that
/// follows an approved VERIFY in its call reads, and nobody approved it. A command no guard
/// judged (a person's, a script's) reads by those alone.
pub fn words(apdu: &[u8], by: Option<Sender>) -> Words {
    let cleared = by.and_then(|s| s.cleared);
    let reads = cleared == Some(Clearance::Reads)
        || crate::mcp::guard::Guard::default().reads(crate::scenario::Target::Card, apdu);
    let approved = !reads && cleared == Some(Clearance::Approved);
    Words {
        name: crate::mcp::guard::short_name(apdu).unwrap_or_default(),
        reads,
        approved,
        by: by.map(|s| s.origin),
        exchange: by.map(|s| s.exchange),
    }
}

impl CardLink for PhoneCard {
    fn status(&self) -> Result<CardStatus, Error> {
        if self.direct {
            let (_, view) = self.link()?;
            return Ok(match view.card.as_ref().map(|a| &a.atr) {
                Some(atr) => CardStatus {
                    status: Status::PRESENT,
                    protocol: None,
                    atr: atr.to_vec(),
                },
                None => CardStatus {
                    status: Status::ABSENT,
                    protocol: None,
                    atr: Vec::new(),
                },
            });
        }
        let atr = self.same_card()?.atr;
        Ok(CardStatus {
            status: Status::PRESENT | Status::POWERED | Status::SPECIFIC,
            // ISO/IEC 14443-4 cards: T=1, as contactless PC/SC readers say (§8.1).
            protocol: Some(Protocol::T1),
            atr,
        })
    }

    fn direct(&self) -> bool {
        self.direct
    }

    fn contactless(&self) -> Result<Option<super::Contactless>, Error> {
        if self.direct {
            let (_, view) = self.link()?;
            return Ok(view.card.as_ref().and_then(contactless_of));
        }
        // The activation the connection is bound to (§8.2): an error once it ended.
        let Bound { facts, storage, .. } = self.same_card()?;
        Ok(facts.map(|f| super::Contactless { facts: *f, storage }))
    }

    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        self.measured = None;
        if self.direct {
            // card::transmit says why first.
            return Err(Error::ProtoMismatch);
        }
        let Bound {
            link,
            number,
            limits,
            storage,
            uid,
            ..
        } = self.same_card()?;
        // Shorter than a command: the link carries none (§6.2).
        if apdu.len() < 4 {
            return self.fail(
                Error::InvalidParameter,
                format!(
                    "This command has {} byte{}; a command has 4 at least.",
                    apdu.len(),
                    if apdu.len() == 1 { "" } else { "s" }
                ),
            );
        }
        // Too long for this activation: never sent (§9.2). The phone sends an ISO-DEP card's
        // commands as they come, and takes a storage card's for it.
        if apdu.len() > limits.max_command {
            let at_most = if storage {
                "takes {} at most for this card"
            } else {
                "sends {} at most"
            };
            return self.fail(
                Error::InvalidParameter,
                format!(
                    "This command has {} bytes; the phone {}.",
                    thousands(apdu.len()),
                    at_most.replace("{}", &thousands(limits.max_command))
                ),
            );
        }
        if !limits.extended && link::form(apdu).extended {
            return self.fail(
                Error::InvalidParameter,
                "This command uses extended length, which this phone doesn't send.",
            );
        }
        if self.longest.0 != uid {
            self.longest = (uid, 0);
        }
        // The settings' time, or its caller's when shorter (§9.3).
        let timeout = match self.sender.and_then(|s| s.within) {
            Some(within) => self.phones.timeout().min(within),
            None => self.phones.timeout(),
        };
        let command = Command {
            apdu: apdu.to_vec(),
            timeout,
            words: words(apdu, self.sender),
        };
        match link.transmit(number, &command, command_wait(&command), &self.stop) {
            Ok(a) if a.bytes.len() > max_response => Err(Error::InsufficientBuffer),
            Ok(a) => {
                self.longest.1 = self.longest.1.max(apdu.len());
                self.measured = Some(a.took);
                Ok(a.bytes)
            }
            Err(f) => self.failed(f, apdu.len(), timeout),
        }
    }

    fn control(&mut self, _code: u32, _data: &[u8], _max: usize) -> Result<Vec<u8>, Error> {
        self.fail(Error::UnsupportedFeature, NO_ESCAPE)
    }

    fn measured(&self) -> Option<Duration> {
        self.measured
    }

    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
        match attr {
            // The phone's name, as a driver gives its model: text ending with a zero.
            Attribute::VendorIfdType => {
                let mut v = self.device.clone().into_bytes();
                v.push(0);
                Ok(v)
            }
            // The longest command to this card (SCARD_ATTR_MAXINPUT), as a 32-bit number.
            Attribute::Maxinput => {
                let limits = self.same_card()?.limits;
                let max = u32::try_from(limits.max_command).unwrap_or(u32::MAX);
                Ok(max.to_le_bytes().to_vec())
            }
            _ => Err(Error::UnsupportedFeature),
        }
    }

    fn disconnect(mut self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
        let r = match disp {
            // The app keeps the card connected: it keeps its selected application.
            Disp::Leave => Ok(()),
            Disp::Reset if self.direct => Ok(()),
            Disp::Reset => match self.reset() {
                // Nothing to reset: the card or the phone is gone.
                Err(Error::RemovedCard | Error::ResetCard | Error::ReaderUnavailable) => Ok(()),
                r => r,
            },
            Disp::PowerDown | Disp::Eject => self.fail(Error::CantDispose, NO_UNPOWER),
        };
        r.map_err(|e| (self as Box<dyn CardLink>, e))
    }

    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
        let (link, view) = self.link()?;
        if matches!(disp, Disp::PowerDown | Disp::Eject) {
            return self.fail(Error::CantDispose, NO_UNPOWER);
        }
        if share == Share::Direct {
            self.direct = true;
            self.bound = None;
            return Ok(());
        }
        match (disp, view.card) {
            // Reset sends `reset` for the current activation, and binds the connection to the
            // one it brings (§8.2).
            (Disp::Reset, Some(a)) if proto != Proto::T0 => {
                match link.reset(a.number, RESET_WAIT + LATE) {
                    Ok(next) => self.bound = Some(next),
                    Err(f) => return self.failed(f, 0, RESET_WAIT),
                }
            }
            // Leave binds it to the current activation; Reset with no card to reset says why.
            _ => self.take_card(proto)?,
        }
        self.direct = false;
        Ok(())
    }

    fn explain(&self, e: Error) -> Option<String> {
        match &*self.said.borrow() {
            Some((said, words)) if *said == e => Some(words.clone()),
            _ => None,
        }
    }

    fn refuses_escape(&self) -> Option<String> {
        Some(NO_ESCAPE.into())
    }

    fn stopper(&self) -> Option<Arc<dyn Stopper>> {
        Some(Arc::new(CardStop {
            phones: self.phones.clone(),
            reader: self.reader.clone(),
            stop: self.stop.clone(),
        }))
    }

    fn sent_by(&mut self, sender: Sender) {
        self.sender = Some(sender);
    }
}

/// A time in seconds with two decimals, rounded half up from whole ms as the phone shows it
/// (§10.1): 1,565 ms is "1.57". Not by `{:.2}`, which rounds the binary value: "1.56".
fn seconds(d: Duration) -> String {
    let hundredths = (d.as_millis() + 5) / 10;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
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
