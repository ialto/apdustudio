// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Access to smart card readers behind two traits, so the window can work with the real PC/SC
//! service or with a fake reader (tests, and later a simulation mode).
//!
//! Errors stay `pcsc::Error`: the texts and return codes shown to the person come from it
//! (see `card::error_text`), whichever implementation produced them.

use std::ffi::CString;
use std::time::Duration;

pub use pcsc::{Attribute, Error, Protocol, State, Status};

/// How the card is shared with other programs (Card Connect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Share {
    Shared,
    Exclusive,
    Direct,
}

/// Which protocol the card may use (Card Connect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proto {
    T0,
    T1,
    Any,
}

/// What happens to the card on disconnection (Card Disconnect dialog).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disp {
    PowerDown,
    Reset,
    Leave,
    Eject,
}

/// One reader as seen by Get Status.
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderStatus {
    pub name: String,
    pub state: State,
    pub atr: Vec<u8>,
}

/// The connected card as seen by Card State.
#[derive(Clone, Debug, PartialEq)]
pub struct CardStatus {
    pub status: Status,
    pub protocol: Option<Protocol>,
    pub atr: Vec<u8>,
}

/// The most readers one SCardGetStatusChange call takes on Windows (MAXIMUM_SMARTCARD_READERS);
/// more fail with SCARD_E_INVALID_VALUE.
pub const STATUS_BATCH: usize = 10;

/// The smart card service: lists readers and opens connections.
pub trait CardSystem: Send {
    /// Reader names in the order the service gives them.
    fn readers(&mut self) -> Result<Vec<String>, Error>;
    /// The current state of at most `STATUS_BATCH` named readers, without waiting for a change.
    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error>;
    /// The current state of each named reader, however many: asks `STATUS_BATCH` at a time.
    fn reader_states(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        let mut out = Vec::with_capacity(names.len());
        for batch in names.chunks(STATUS_BATCH) {
            out.extend(self.status_batch(batch)?);
        }
        Ok(out)
    }
    /// Connects to the card in `reader` (or to the reader itself with `Share::Direct`).
    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error>;
}

/// An open connection to a card (or to a reader, in direct mode).
pub trait CardLink: Send {
    fn status(&self) -> Result<CardStatus, Error>;
    /// A Direct connection: to the reader, which takes control codes, not the card's commands.
    fn direct(&self) -> bool;
    /// Sends an APDU (SCardTransmit); the answer is at most `max_response` bytes.
    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error>;
    /// Sends a control code to the reader (SCardControl).
    fn control(&mut self, code: u32, data: &[u8], max_response: usize) -> Result<Vec<u8>, Error>;
    /// Reads one of the reader's attributes (SCardGetAttrib), as the driver gives it.
    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error>;
    /// Ends the connection. On failure the connection is handed back with the error.
    fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)>;
    /// Connects again (SCardReconnect), the card left, reset or unpowered first, with this
    /// share mode and protocol.
    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error>;
}

/// True for the errors of a service context that no longer works: the service stopped
/// (Windows stops it when its last reader goes, and starts it again with the next) or
/// restarted. A new context may work.
pub fn stale_context(e: Error) -> bool {
    matches!(
        e,
        Error::ServiceStopped | Error::NoService | Error::InvalidHandle
    )
}

/// Whether a card is in the reader, as far as its state tells: None while the state can't be
/// read (SCARD_STATE_UNAVAILABLE: Windows says so while a Direct connection holds the reader).
pub fn card_present(state: State) -> Option<bool> {
    if state.contains(State::PRESENT) {
        Some(true)
    } else if state.contains(State::EMPTY) {
        Some(false)
    } else {
        None
    }
}

/// Opens the smart card service; called at start and again when the service was not running.
pub type SystemOpener = Box<dyn Fn() -> Result<Box<dyn CardSystem>, Error> + Send>;

// ------------------------------------------------------------------------------- PC/SC

/// The Windows smart card service (WinSCard) or pcsc-lite, through the `pcsc` crate.
pub struct PcscSystem {
    ctx: pcsc::Context,
}

impl PcscSystem {
    pub fn establish() -> Result<Self, Error> {
        Ok(PcscSystem {
            ctx: pcsc::Context::establish(pcsc::Scope::User)?,
        })
    }

    /// The opener the app uses outside tests.
    pub fn opener() -> SystemOpener {
        Box::new(|| Ok(Box::new(PcscSystem::establish()?) as Box<dyn CardSystem>))
    }
}

fn c_name(name: &str) -> Result<CString, Error> {
    CString::new(name).map_err(|_| Error::UnknownReader)
}

impl CardSystem for PcscSystem {
    fn readers(&mut self) -> Result<Vec<String>, Error> {
        Ok(self
            .ctx
            .list_readers_owned()?
            .into_iter()
            .map(|c| c.to_string_lossy().into_owned())
            .collect())
    }

    fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
        let mut states = names
            .iter()
            .map(|n| Ok(pcsc::ReaderState::new(c_name(n)?, State::UNAWARE)))
            .collect::<Result<Vec<_>, Error>>()?;
        self.ctx.get_status_change(Duration::ZERO, &mut states)?;
        Ok(states
            .iter()
            .map(|s| ReaderStatus {
                name: s.name().to_string_lossy().into_owned(),
                state: s.event_state(),
                atr: s.atr().to_vec(),
            })
            .collect())
    }

    fn connect(
        &mut self,
        reader: &str,
        share: Share,
        proto: Proto,
    ) -> Result<Box<dyn CardLink>, Error> {
        let (mode, protos) = pcsc_modes(share, proto);
        let card = self.ctx.connect(&c_name(reader)?, mode, protos)?;
        Ok(Box::new(PcscLink {
            card,
            direct: share == Share::Direct,
        }))
    }
}

/// The share mode and protocols to ask PC/SC for: Direct asks for no protocol.
fn pcsc_modes(share: Share, proto: Proto) -> (pcsc::ShareMode, pcsc::Protocols) {
    let protos = match proto {
        Proto::T0 => pcsc::Protocols::T0,
        Proto::T1 => pcsc::Protocols::T1,
        Proto::Any => pcsc::Protocols::ANY,
    };
    match share {
        Share::Shared => (pcsc::ShareMode::Shared, protos),
        Share::Exclusive => (pcsc::ShareMode::Exclusive, protos),
        Share::Direct => (pcsc::ShareMode::Direct, pcsc::Protocols::UNDEFINED),
    }
}

fn pcsc_disposition(disp: Disp) -> pcsc::Disposition {
    match disp {
        Disp::PowerDown => pcsc::Disposition::UnpowerCard,
        Disp::Reset => pcsc::Disposition::ResetCard,
        Disp::Leave => pcsc::Disposition::LeaveCard,
        Disp::Eject => pcsc::Disposition::EjectCard,
    }
}

struct PcscLink {
    card: pcsc::Card,
    /// Connected in Direct mode, with no protocol: pcsc's transmit would panic.
    direct: bool,
}

impl CardLink for PcscLink {
    fn status(&self) -> Result<CardStatus, Error> {
        let s = self.card.status2_owned()?;
        Ok(CardStatus {
            status: s.status(),
            // Windows gives the protocol the card was last used with: a Direct connection
            // uses none (SCARD_PROTOCOL_UNDEFINED).
            protocol: s.protocol2().filter(|_| !self.direct),
            atr: s.atr().to_vec(),
        })
    }

    fn direct(&self) -> bool {
        self.direct
    }

    fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        if self.direct {
            // card::transmit says why first; this only keeps pcsc from panicking.
            return Err(Error::ProtoMismatch);
        }
        let mut buf = vec![0u8; max_response];
        Ok(self.card.transmit(apdu, &mut buf)?.to_vec())
    }

    fn control(&mut self, code: u32, data: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
        let mut buf = vec![0u8; max_response];
        // DWORD is u32 on Windows and macOS, and unsigned long (u64) on 64-bit Linux.
        #[allow(clippy::useless_conversion)]
        let code = pcsc::ffi::DWORD::from(code);
        Ok(self.card.control(code, data, &mut buf)?.to_vec())
    }

    fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
        self.card.get_attribute_owned(attr)
    }

    fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
        self.card
            .disconnect(pcsc_disposition(disp))
            .map_err(|(card, e)| {
                let direct = self.direct;
                (Box::new(PcscLink { card, direct }) as Box<dyn CardLink>, e)
            })
    }

    fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
        let (mode, protos) = pcsc_modes(share, proto);
        self.card.reconnect(mode, protos, pcsc_disposition(disp))?;
        self.direct = share == Share::Direct;
        Ok(())
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Talks to the real smart card service; run with `cargo test -- --ignored`.
    /// Without a reader the service answers "no readers" (or isn't running at all).
    #[test]
    #[ignore]
    fn the_real_service_answers() {
        match PcscSystem::establish() {
            Err(e) => assert!(
                matches!(e, Error::NoService | Error::ServiceStopped),
                "unexpected: {e:?}"
            ),
            Ok(mut s) => match s.readers() {
                Ok(names) => {
                    let states = s.reader_states(&names).expect("reader states");
                    assert_eq!(states.len(), names.len());
                    eprintln!("readers: {states:?}");
                }
                Err(e) => assert_eq!(e, Error::NoReadersAvailable),
            },
        }
    }

    /// A direct connection, which needs no card, to the first reader reconnects (the card,
    /// if any, left as it is) and disconnects. Without a reader there is nothing to do.
    #[test]
    #[ignore]
    fn a_direct_connection_reconnects() {
        let Ok(mut s) = PcscSystem::establish() else {
            return;
        };
        let Some(name) = s.readers().ok().and_then(|n| n.into_iter().next()) else {
            return;
        };
        let mut link = s
            .connect(&name, Share::Direct, Proto::Any)
            .expect("a direct connection");
        link.reconnect(Share::Direct, Proto::Any, Disp::Leave)
            .expect("reconnect");
        eprintln!("{name}: reconnected");
        link.disconnect(Disp::Leave)
            .map_err(|(_, e)| e)
            .expect("disconnect");
    }
}

// -------------------------------------------------------------------------------- fake

/// A scripted reader for tests (and, later, a simulation mode): no hardware needed.
///
/// `FakeSystem` is a cheap handle to shared state, so a test keeps one copy to script answers
/// and read back what the app sent, while the app owns the others.
#[cfg_attr(not(test), allow(dead_code))]
pub mod fake {
    use super::*;
    use std::sync::{Arc, Mutex, PoisonError};

    /// A card sitting in a fake reader.
    #[derive(Clone, Debug)]
    pub struct FakeCard {
        pub atr: Vec<u8>,
        pub protocol: Protocol,
    }

    #[derive(Clone, Debug)]
    pub struct FakeReader {
        pub name: String,
        pub card: Option<FakeCard>,
    }

    /// Something the app sent, in order.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Sent {
        Connect {
            reader: String,
            share: Share,
            proto: Proto,
        },
        Transmit(Vec<u8>),
        Control(u32, Vec<u8>),
        Attribute(Attribute),
        Disconnect(Disp),
        Reconnect {
            share: Share,
            proto: Proto,
            disp: Disp,
        },
    }

    #[derive(Default)]
    pub struct FakeState {
        pub readers: Vec<FakeReader>,
        /// Error returned when the app opens the service (e.g. `Error::NoService`).
        pub open_error: Option<Error>,
        /// Answers to APDUs, matched on the exact bytes sent.
        pub answers: Vec<(Vec<u8>, Vec<u8>)>,
        /// Answers of the card in one reader, before `answers`: (reader, APDU, answer).
        pub reader_answers: Vec<(String, Vec<u8>, Vec<u8>)>,
        /// Each APDU sent, with the reader it went to.
        pub routed: Vec<(String, Vec<u8>)>,
        /// Answers to control codes, matched on code and data.
        pub control_answers: Vec<(u32, Vec<u8>, Vec<u8>)>,
        /// The reader's attributes; any other is "not supported", as many drivers answer.
        pub attributes: Vec<(Attribute, Vec<u8>)>,
        /// Answer to an APDU that has no script ("instruction not supported").
        pub default_answer: Vec<u8>,
        /// How long each APDU takes to answer (a slow card).
        pub delay: Duration,
        /// APDUs the fake panics on, as a driver's bug would.
        pub panics: Vec<Vec<u8>>,
        /// Readers a Direct connection holds: their state can't be read meanwhile, as on Windows.
        pub held_direct: Vec<String>,
        /// How many times the service stopped: a context opened before fails.
        pub stops: u32,
        pub sent: Vec<Sent>,
    }

    #[derive(Clone, Default)]
    pub struct FakeSystem {
        pub state: Arc<Mutex<FakeState>>,
        /// The service's `stops` when this context was opened.
        opened_at: u32,
    }

    impl FakeSystem {
        /// One reader with a T=1 card in it.
        pub fn with_card(reader: &str, atr: &[u8]) -> Self {
            let f = FakeSystem::default();
            {
                let mut s = f.state.lock().unwrap_or_else(PoisonError::into_inner);
                s.default_answer = vec![0x6D, 0x00];
                s.readers.push(FakeReader {
                    name: reader.to_string(),
                    card: Some(FakeCard {
                        atr: atr.to_vec(),
                        protocol: Protocol::T1,
                    }),
                });
            }
            f
        }

        /// Adds a reader with a T=1 card in it.
        pub fn add_reader(&self, reader: &str, atr: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .push(FakeReader {
                    name: reader.to_string(),
                    card: Some(FakeCard {
                        atr: atr.to_vec(),
                        protocol: Protocol::T1,
                    }),
                });
            self
        }

        /// The card in `reader` answers `response` whenever `apdu` is sent to it.
        pub fn answer_in(&self, reader: &str, apdu: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .reader_answers
                .push((reader.to_string(), apdu.to_vec(), response.to_vec()));
            self
        }

        /// The APDUs sent to `reader`, in order.
        pub fn sent_to(&self, reader: &str) -> Vec<Vec<u8>> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .routed
                .iter()
                .filter(|(r, _)| r == reader)
                .map(|(_, a)| a.clone())
                .collect()
        }

        /// Panics whenever `apdu` is sent, as a bug would (what survives it).
        pub fn panic_on(&self, apdu: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .panics
                .push(apdu.to_vec());
            self
        }

        /// Answers `response` whenever `apdu` is sent.
        pub fn answer(&self, apdu: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .answers
                .push((apdu.to_vec(), response.to_vec()));
            self
        }

        pub fn answer_control(&self, code: u32, data: &[u8], response: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .control_answers
                .push((code, data.to_vec(), response.to_vec()));
            self
        }

        /// Gives the reader the attribute `attr` with this value.
        pub fn attribute(&self, attr: Attribute, value: &[u8]) -> &Self {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .attributes
                .push((attr, value.to_vec()));
            self
        }

        /// Takes the card out of (None) or puts one into the first reader.
        pub fn set_card(&self, card: Option<FakeCard>) {
            if let Some(r) = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .first_mut()
            {
                r.card = card;
            }
        }

        pub fn sent(&self) -> Vec<Sent> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .clone()
        }

        /// The opener to hand to the app.
        pub fn opener(&self) -> SystemOpener {
            let me = self.clone();
            Box::new(move || {
                let s = me.state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(e) = s.open_error {
                    return Err(e);
                }
                let opened = FakeSystem {
                    state: me.state.clone(),
                    opened_at: s.stops,
                };
                Ok(Box::new(opened) as Box<dyn CardSystem>)
            })
        }

        /// The service stops and starts again, as Windows' does when its readers go and come:
        /// the contexts opened before fail (SCARD_E_SERVICE_STOPPED).
        pub fn stop_service(&self) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .stops += 1;
        }

        /// Err once the service stopped since this context was opened.
        fn alive(&self) -> Result<(), Error> {
            let stops = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .stops;
            if stops == self.opened_at {
                Ok(())
            } else {
                Err(Error::ServiceStopped)
            }
        }

        /// A Direct connection holds `reader` (true) or lets it go.
        fn hold(&self, reader: &str, held: bool) {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if held {
                s.held_direct.push(reader.to_string());
            } else if let Some(i) = s.held_direct.iter().position(|r| r == reader) {
                s.held_direct.remove(i);
            }
        }

        fn card_in(&self, reader: &str) -> Result<Option<FakeCard>, Error> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .iter()
                .find(|r| r.name == reader)
                .map(|r| r.card.clone())
                .ok_or(Error::UnknownReader)
        }
    }

    impl CardSystem for FakeSystem {
        fn readers(&mut self) -> Result<Vec<String>, Error> {
            self.alive()?;
            let names: Vec<String> = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .readers
                .iter()
                .map(|r| r.name.clone())
                .collect();
            if names.is_empty() {
                Err(Error::NoReadersAvailable)
            } else {
                Ok(names)
            }
        }

        fn status_batch(&mut self, names: &[String]) -> Result<Vec<ReaderStatus>, Error> {
            // Like Windows: more than STATUS_BATCH readers in one call is refused.
            if names.len() > STATUS_BATCH {
                return Err(Error::InvalidValue);
            }
            self.alive()?;
            names
                .iter()
                .map(|n| {
                    let card = self.card_in(n)?;
                    let held = self
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .held_direct
                        .contains(n);
                    Ok(ReaderStatus {
                        name: n.clone(),
                        state: if held {
                            State::UNAVAILABLE
                        } else if card.is_some() {
                            State::PRESENT
                        } else {
                            State::EMPTY
                        },
                        atr: card.map(|c| c.atr).unwrap_or_default(),
                    })
                })
                .collect()
        }

        fn connect(
            &mut self,
            reader: &str,
            share: Share,
            proto: Proto,
        ) -> Result<Box<dyn CardLink>, Error> {
            self.alive()?;
            let card = self.card_in(reader)?;
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Connect {
                    reader: reader.to_string(),
                    share,
                    proto,
                });
            let direct = share == Share::Direct;
            if direct {
                self.hold(reader, true);
            }
            match (card, share) {
                (Some(card), _) => Ok(Box::new(FakeLink {
                    system: self.clone(),
                    reader: reader.to_string(),
                    card: Some(card),
                    direct,
                })),
                (None, Share::Direct) => Ok(Box::new(FakeLink {
                    system: self.clone(),
                    reader: reader.to_string(),
                    card: None,
                    direct,
                })),
                (None, _) => Err(Error::NoSmartcard),
            }
        }
    }

    struct FakeLink {
        system: FakeSystem,
        reader: String,
        card: Option<FakeCard>,
        direct: bool,
    }

    impl Drop for FakeLink {
        fn drop(&mut self) {
            if self.direct {
                self.system.hold(&self.reader, false);
            }
        }
    }

    impl FakeLink {
        fn fits(resp: Vec<u8>, max_response: usize) -> Result<Vec<u8>, Error> {
            if resp.len() > max_response {
                Err(Error::InsufficientBuffer)
            } else {
                Ok(resp)
            }
        }
    }

    impl CardLink for FakeLink {
        fn status(&self) -> Result<CardStatus, Error> {
            match &self.card {
                Some(c) => Ok(CardStatus {
                    status: Status::PRESENT | Status::POWERED | Status::SPECIFIC,
                    protocol: (!self.direct).then_some(c.protocol),
                    atr: c.atr.clone(),
                }),
                None => Ok(CardStatus {
                    status: Status::ABSENT,
                    protocol: None,
                    atr: Vec::new(),
                }),
            }
        }

        fn direct(&self) -> bool {
            self.direct
        }

        fn transmit(&mut self, apdu: &[u8], max_response: usize) -> Result<Vec<u8>, Error> {
            if self.direct {
                // As PcscLink: card::transmit refuses first.
                return Err(Error::ProtoMismatch);
            }
            if self.card.is_none() {
                return Err(Error::NoSmartcard);
            }
            let (delay, panics) = {
                let s = self
                    .system
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                (s.delay, s.panics.iter().any(|a| a == apdu))
            };
            if panics {
                panic!(
                    "a fake driver's bug on {}",
                    crate::scenario::hex_spaced(apdu)
                );
            }
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Transmit(apdu.to_vec()));
            s.routed.push((self.reader.clone(), apdu.to_vec()));
            let own = s
                .reader_answers
                .iter()
                .find(|(r, a, _)| *r == self.reader && a == apdu)
                .map(|(_, _, r)| r.clone());
            let resp = own
                .or_else(|| {
                    s.answers
                        .iter()
                        .find(|(a, _)| a == apdu)
                        .map(|(_, r)| r.clone())
                })
                .unwrap_or_else(|| s.default_answer.clone());
            Self::fits(resp, max_response)
        }

        fn control(
            &mut self,
            code: u32,
            data: &[u8],
            max_response: usize,
        ) -> Result<Vec<u8>, Error> {
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Control(code, data.to_vec()));
            let resp = s
                .control_answers
                .iter()
                .find(|(c, d, _)| *c == code && d == data)
                .map(|(_, _, r)| r.clone())
                .ok_or(Error::InvalidParameter)?;
            Self::fits(resp, max_response)
        }

        fn attribute(&self, attr: Attribute) -> Result<Vec<u8>, Error> {
            let mut s = self
                .system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            s.sent.push(Sent::Attribute(attr));
            s.attributes
                .iter()
                .find(|(a, _)| *a == attr)
                .map(|(_, v)| v.clone())
                .ok_or(Error::UnsupportedFeature)
        }

        fn disconnect(self: Box<Self>, disp: Disp) -> Result<(), (Box<dyn CardLink>, Error)> {
            self.system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Disconnect(disp));
            Ok(())
        }

        fn reconnect(&mut self, share: Share, proto: Proto, disp: Disp) -> Result<(), Error> {
            self.system
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent
                .push(Sent::Reconnect { share, proto, disp });
            // The card as it is now: taken out, put back or changed since the connection.
            self.card = self.system.card_in(&self.reader)?;
            match (&self.card, share) {
                (None, Share::Direct) | (Some(_), _) => {
                    let direct = share == Share::Direct;
                    if direct != self.direct {
                        self.system.hold(&self.reader, direct);
                    }
                    self.direct = direct;
                    Ok(())
                }
                (None, _) => Err(Error::NoSmartcard),
            }
        }
    }
}
