// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The phone readers, with simulated phones: listed after the PC/SC readers, the errors as
//! PC/SC names them with words that help, through `stall` as PC/SC's.

use super::link::Limits;
use super::pairing::Paired;
use super::simulated::{Simulated, TypeA};
use super::*;
use crate::card::{self, ExchangeError};
use crate::reader::fake::FakeSystem;

const SELECT: [u8; 12] = [
    0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x00,
];
const FCI: [u8; 12] = [
    0x6F, 0x08, 0x84, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0x90, 0x00,
];

fn card() -> TypeA {
    TypeA {
        uid: vec![0x08, 0xA1, 0x23, 0x45],
        historical: b"APDU".to_vec(),
    }
}

/// A simulated phone whose card answers SELECT of ApduStudio's made-up AID.
fn phone() -> (Arc<Simulated>, FakeSystem) {
    let c = card();
    let reader = Simulated::reader_for(&c);
    reader.answer(&SELECT, &FCI);
    (Arc::new(Simulated::new(c, reader.clone())), reader)
}

/// PC/SC with one reader, and `phones`.
fn system(phones: &Phones) -> (Box<dyn CardSystem>, FakeSystem) {
    let pcsc = FakeSystem::with_card("PC/SC Reader 0", &[0x3B, 0x00]);
    let s = (opener(pcsc.raw_opener(), phones.clone()))().expect("the system");
    (s, pcsc)
}

fn paired(device: &str, fp: u8) -> Paired {
    Paired {
        device: device.into(),
        fingerprint: Fingerprint([fp; 32]),
        paired: "2026-12-19".into(),
    }
}

#[test]
fn the_contactless_atr_is_pcsc_part_3_s() {
    assert_eq!(
        card().atr(),
        vec![0x3B, 0x84, 0x80, 0x01, 0x41, 0x50, 0x44, 0x55, 0x05]
    );
}

#[test]
fn the_phones_come_after_the_pcsc_readers() {
    let phones = Phones::default();
    let (mut s, pcsc) = system(&phones);
    assert_eq!(s.readers(), Ok(vec!["PC/SC Reader 0".to_string()]));

    let (p, _) = phone();
    phones.add_simulated("Demo", p);
    assert_eq!(
        s.readers(),
        Ok(vec![
            "PC/SC Reader 0".to_string(),
            "Phone Demo (NFC)".to_string()
        ])
    );
    let names = s.readers().unwrap();
    let states = s.reader_states(&names).unwrap();
    assert_eq!(states[0].name, "PC/SC Reader 0");
    assert_eq!(states[1].state, State::PRESENT);
    assert_eq!(states[1].atr, card().atr());

    // Without PC/SC's service, the phone is still there.
    pcsc.service_down(true);
    let mut s = (opener(pcsc.raw_opener(), phones.clone()))().expect("the phones");
    assert_eq!(s.readers(), Ok(vec!["Phone Demo (NFC)".to_string()]));
}

/// Without a phone, the composite says what PC/SC says, errors included.
#[test]
fn without_a_phone_pcsc_speaks_alone() {
    let phones = Phones::default();
    let pcsc = FakeSystem::default();
    pcsc.service_down(true);
    let open = opener(pcsc.raw_opener(), phones);
    assert_eq!(open().err(), Some(Error::NoService));
    pcsc.service_down(false);
    let mut s = open().expect("the service");
    assert_eq!(s.readers(), Err(Error::NoReadersAvailable));
}

/// The paired phones are listed while ApduStudio listens, unavailable until they link.
#[test]
fn a_paired_phone_is_listed_while_listening() {
    let phones = Phones::default();
    phones.set_paired(&[paired("Pixel 6", 1)]);
    let (mut s, _) = system(&phones);
    assert_eq!(s.readers().unwrap().len(), 1, "not listening");
    phones.set_listening(true);
    let name = "Phone Pixel 6 (NFC)".to_string();
    assert_eq!(s.readers().unwrap()[1], name);
    assert_eq!(
        s.reader_states(std::slice::from_ref(&name)).unwrap()[0].state,
        State::UNAVAILABLE
    );
    assert_eq!(
        s.connect(&name, Share::Shared, Proto::Any).err(),
        Some(Error::ReaderUnavailable)
    );

    let (p, _) = phone();
    let before = phones.changes();
    assert!(phones.linked(&Fingerprint([1; 32]), p.clone()));
    assert!(
        !phones.linked(&Fingerprint([2; 32]), p.clone()),
        "not paired"
    );
    assert!(phones.changes() > before);
    let mut l = s.connect(&name, Share::Shared, Proto::Any).expect("linked");
    assert_eq!(l.transmit(&SELECT, 258), Ok(FCI.to_vec()));

    // Paired again (another phone forgotten, say): the link stays.
    phones.set_paired(&[paired("Pixel 6", 1), paired("LAB", 3)]);
    assert!(phones.shown()[0].linked);
    // The listener stops: the phone is let go, and no longer listed.
    phones.set_listening(false);
    assert_eq!(s.readers().unwrap().len(), 1);
    assert!(!phones.shown()[0].linked);
}

#[test]
fn a_command_goes_to_the_card_and_class_ff_to_the_phone() {
    let phones = Phones::default();
    let (p, reader) = phone();
    phones.add_simulated("Demo", p);
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .expect("a card");
    let st = l.status().unwrap();
    assert_eq!(st.protocol, Some(Protocol::T1));
    assert_eq!(st.atr, card().atr());
    assert_eq!(l.transmit(&SELECT, 258), Ok(FCI.to_vec()));
    assert_eq!(
        l.transmit(&[0xFF, 0xCA, 0x00, 0x00, 0x00], 258),
        Ok(vec![0x08, 0xA1, 0x23, 0x45, 0x90, 0x00])
    );
    assert_eq!(
        l.transmit(&[0xFF, 0xCA, 0x01, 0x00, 0x00], 258),
        Ok(vec![0x41, 0x50, 0x44, 0x55, 0x90, 0x00])
    );
    assert_eq!(
        l.transmit(&[0xFF, 0xCA, 0x00, 0x00, 0x02], 258),
        Ok(vec![0x6C, 0x04])
    );
    assert_eq!(
        l.transmit(&[0xFF, 0xCA, 0x02, 0x00, 0x00], 258),
        Ok(vec![0x6A, 0x81])
    );
    // The card got only what is for it.
    assert_eq!(reader.sent_to("phone"), vec![SELECT.to_vec()]);
    assert_eq!(
        l.attribute(Attribute::VendorIfdType),
        Ok(b"Demo\0".to_vec())
    );
    assert_eq!(
        l.attribute(Attribute::Maxinput),
        Ok(65_279u32.to_le_bytes().to_vec())
    );
    assert_eq!(
        l.attribute(Attribute::VendorName),
        Err(Error::UnsupportedFeature)
    );
}

/// A card lost: SCARD_W_REMOVED_CARD with the phone's words, until Reconnect once it is back.
#[test]
fn a_card_lost_is_said_and_reconnects() {
    let phones = Phones::default();
    let (p, _) = phone();
    phones.add_simulated("Demo", p.clone());
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    assert!(card::transmit(l.as_mut(), &SELECT, 256).is_ok());
    p.lay(false);
    let e = card::transmit(l.as_mut(), &SELECT, 256).unwrap_err();
    assert_eq!(e, ExchangeError::Said(Error::RemovedCard, CARD_GONE.into()));
    assert!(
        e.to_string()
            .starts_with("The phone lost the card. Hold it still")
            && e.to_string().contains("SCARD_W_REMOVED_CARD"),
        "{e}"
    );
    assert_eq!(l.status().err(), Some(Error::RemovedCard));
    let names = s.readers().unwrap();
    assert_eq!(s.reader_states(&names).unwrap()[1].state, State::EMPTY);
    assert_eq!(
        l.reconnect(Share::Shared, Proto::Any, Disp::Leave),
        Err(Error::NoSmartcard)
    );
    p.lay(true);
    assert_eq!(
        l.transmit(&SELECT, 258),
        Err(Error::RemovedCard),
        "another card"
    );
    l.reconnect(Share::Shared, Proto::Any, Disp::Leave)
        .expect("the card back");
    assert_eq!(l.transmit(&SELECT, 258), Ok(FCI.to_vec()));
}

/// Reset turns reader mode off and on; Unpower and Eject are refused with what to do.
#[test]
fn reset_goes_and_unpower_is_refused() {
    let phones = Phones::default();
    let (p, reader) = phone();
    phones.add_simulated("Demo", p);
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    assert!(l.transmit(&SELECT, 258).is_ok());
    l.reconnect(Share::Shared, Proto::Any, Disp::Reset)
        .expect("a reset");
    assert!(reader.sent().iter().any(|x| matches!(
        x,
        crate::reader::fake::Sent::Reconnect {
            disp: Disp::Reset,
            ..
        }
    )));
    assert_eq!(
        l.transmit(&SELECT, 258),
        Ok(FCI.to_vec()),
        "still connected"
    );
    assert_eq!(
        l.reconnect(Share::Shared, Proto::Any, Disp::PowerDown),
        Err(Error::UnsupportedFeature)
    );
    assert_eq!(
        l.explain(Error::UnsupportedFeature).as_deref(),
        Some(NO_UNPOWER)
    );
    let Err((l, e)) = l.disconnect(Disp::PowerDown) else {
        panic!("unpower is refused");
    };
    assert_eq!(e, Error::UnsupportedFeature);
    assert!(l.disconnect(Disp::Leave).is_ok());
}

/// A command longer than the phone sends is refused before it is sent, with both figures;
/// an extended one, when the phone sends none.
#[test]
fn a_command_too_long_is_refused_before_it_is_sent() {
    let c = card();
    let reader = Simulated::reader_for(&c);
    let p = Arc::new(Simulated::new(c, reader.clone()).with_limits(Limits {
        max_command: 261,
        extended: false,
    }));
    let phones = Phones::default();
    phones.add_simulated("Small", p);
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Small (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    let mut long = vec![0x00, 0xD6, 0x00, 0x00, 0x00, 0x01, 0x10];
    long.extend(vec![0xAB; 0x110]);
    let e = card::transmit(l.as_mut(), &long, 256).unwrap_err();
    assert_eq!(
        e.to_string(),
        "This command has 279 bytes; the phone sends 261 at most \
         (SCARD_E_INVALID_PARAMETER, 0x80100004)"
    );
    let extended = [0x00, 0xB0, 0x00, 0x00, 0x00, 0x01, 0x00];
    let e = card::transmit(l.as_mut(), &extended, 256).unwrap_err();
    assert!(e.to_string().contains("extended APDU"), "{e}");
    assert!(reader.sent_to("phone").is_empty(), "nothing sent");
    assert_eq!(thousands(65_279), "65,279");
    assert_eq!(thousands(70_000), "70,000");
    assert_eq!(thousands(999), "999");
}

/// The person at the phone stops the link: the reader is no longer available, said so.
#[test]
fn the_link_ended_on_the_phone_is_said() {
    let phones = Phones::default();
    let (p, _) = phone();
    phones.add_simulated("Demo", p.clone());
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    p.stop("The person at the phone stopped the link.");
    let e = card::transmit(l.as_mut(), &SELECT, 256).unwrap_err();
    assert_eq!(
        e,
        ExchangeError::Said(
            Error::ReaderUnavailable,
            "The person at the phone stopped the link.".into()
        )
    );
    let names = s.readers().unwrap();
    assert_eq!(
        s.reader_states(&names).unwrap()[1].state,
        State::UNAVAILABLE
    );
    assert_eq!(
        s.connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
            .err(),
        Some(Error::ReaderUnavailable)
    );
}

/// A phone takes no CCID escape command; Direct reaches the phone without a card.
#[test]
fn direct_reaches_the_phone_and_escape_commands_are_refused() {
    let phones = Phones::default();
    let (p, _) = phone();
    phones.add_simulated("Demo", p.clone());
    p.lay(false);
    let (mut s, _) = system(&phones);
    assert_eq!(
        s.connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
            .err(),
        Some(Error::NoSmartcard)
    );
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Direct, Proto::Any)
        .expect("direct");
    assert!(l.direct());
    assert_eq!(l.status().unwrap().status, Status::ABSENT);
    assert_eq!(l.control(0x3136B0, &[], 16), Err(Error::UnsupportedFeature));
    assert!(l
        .explain(Error::UnsupportedFeature)
        .unwrap()
        .contains("CCID"));
    assert_eq!(
        card::transmit(l.as_mut(), &SELECT, 256),
        Err(ExchangeError::Direct)
    );
}

/// A phone's command that doesn't come back is given up as a PC/SC reader's (`stall`).
#[test]
fn a_phone_that_doesnt_answer_stalls_as_a_reader() {
    let phones = Phones::default();
    let (p, reader) = phone();
    reader.hang_on(&SELECT);
    phones.add_simulated("Demo", p);
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    let r = stall::stop_when(|| true, || l.transmit(&SELECT, 258));
    assert_eq!(r, Err(stall::STALLED));
    assert_eq!(s.stalls().len(), 1);
    assert_eq!(s.stalls()[0].reader, "Phone Demo (NFC)");
    // The phone's state is still read meanwhile.
    let names = s.readers().unwrap();
    assert_eq!(s.reader_states(&names).unwrap()[1].state, State::PRESENT);
    reader.release();
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while l.stall().is_some() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(l.transmit(&SELECT, 258), Ok(FCI.to_vec()));
}

#[test]
fn a_command_s_words_for_the_phone() {
    let w = words(&SELECT, Some(Origin::Agent));
    assert_eq!(w.name, "SELECT (00 A4)");
    assert!(w.reads);
    let verify = words(&[0x00, 0x20, 0x00, 0x80, 0x02, 0x12, 0x34], None);
    assert!(!verify.reads);
    assert!(verify.name.starts_with("VERIFY"), "{}", verify.name);
}
