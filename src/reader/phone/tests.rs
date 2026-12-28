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
use crate::reader::Origin;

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
        last_linked: String::new(),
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

/// A PC/SC reader keeps its name: a phone whose reader would have the same name isn't listed,
/// and connecting by that name reaches PC/SC's reader, never the phone.
#[test]
fn a_pcsc_reader_s_name_is_never_a_phone_s() {
    let phones = Phones::default();
    let pcsc = FakeSystem::with_card("Phone Demo (NFC)", &[0x3B, 0x00]);
    let mut s = (opener(pcsc.raw_opener(), phones.clone()))().expect("the system");
    let (p, _) = phone();
    phones.add_simulated("Demo", p);
    assert_eq!(s.readers(), Ok(vec!["Phone Demo (NFC)".to_string()]));
    let states = s.reader_states(&["Phone Demo (NFC)".to_string()]).unwrap();
    assert_eq!(states[0].atr, vec![0x3B, 0x00], "PC/SC's card");
    let c = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .expect("PC/SC's reader");
    assert_eq!(c.status().unwrap().atr, vec![0x3B, 0x00]);
}

/// What a phone calls itself is shown on one line, without control, bidirectional or
/// invisible characters, 40 characters at most.
#[test]
fn a_phone_s_name_is_cleaned_before_it_is_shown() {
    assert_eq!(clean_name("Pixel 6"), "Pixel 6");
    assert_eq!(clean_name("  Pixel\n6\t\r "), "Pixel 6");
    // A right-to-left override would show "Pixel 6" backwards, or another name.
    assert_eq!(
        clean_name("Pixel\u{202E}6 \u{200B}\u{2066}x\u{2069}"),
        "Pixel6 x"
    );
    assert_eq!(clean_name("\u{1B}[31mred\u{7}"), "[31mred");
    assert_eq!(clean_name("\u{FEFF}\u{200D}"), "");
    assert_eq!(clean_name("Line\u{2028}break"), "Line break");
    let long = clean_name(&"x".repeat(100));
    assert_eq!(long.chars().count(), NAME_MAX);
    // The pair question shows the cut; a name that fits, none.
    let asked = pairing::question(&"x".repeat(100), "12 34");
    assert!(
        asked.contains(&format!("\"{}…\"", "x".repeat(NAME_MAX))),
        "{asked}"
    );
    let asked = pairing::question(&"x".repeat(NAME_MAX), "12 34");
    assert!(
        asked.contains(&format!("\"{}\"", "x".repeat(NAME_MAX))),
        "{asked}"
    );
    assert_eq!(clean_name(&"\u{00E9}".repeat(50)).chars().count(), NAME_MAX);
    assert_eq!(clean_text("a  b", 3), "a b");
    assert_eq!(clean_text("ab cd", 3), "ab");
    // A run of Cc, Zs, Zl and Zp between kept characters is one space, none at either end; Cf,
    // Cn and Co go with no space left.
    assert_eq!(clean_name("Pixel\u{00A0}6"), "Pixel 6");
    assert_eq!(
        clean_name("\u{00A0}\tPixel \u{3000}\u{2029}\u{0085}\t6\u{00A0}\u{2028}"),
        "Pixel 6"
    );
    assert_eq!(
        clean_name("Pi\u{200B}x\u{E0041}el\u{00AD} \u{200B} 6"),
        "Pixel 6"
    );
    assert_eq!(clean_name("\u{00A0}\t\u{2028}"), "");
    // A name the cleaning empties is told by its emptiness: "Phone (NFC)", shown "Phone"; a
    // model named "Phone" is "Phone Phone (NFC)".
    assert_eq!(reader_name(&clean_name("\u{FEFF}\u{E0041}")), "Phone (NFC)");
    assert_eq!(shown_name(&clean_name("\u{FEFF}")), "Phone");
    assert_eq!(reader_name(&clean_name("Phone")), "Phone Phone (NFC)");
    assert_eq!(shown_name("Phone"), "Phone");
    // The emptied names after the first, "(2)", "(3)"..., read "Phone (2)" where a name is
    // shown alone, their reader's name without " (NFC)".
    for (named, shown) in [("(2)", "Phone (2)"), ("(12)", "Phone (12)")] {
        assert_eq!(shown_name(named), shown);
        assert_eq!(reader_name(named), format!("{shown} (NFC)"));
    }
    for named in ["Phone (2)", "Phone 2", "(x)", "()", "(2) (2)"] {
        assert_eq!(reader_name(named), format!("Phone {named} (NFC)"));
        assert_eq!(shown_name(named), named);
    }
    let edge = format!("{}\u{00A0}x", "y".repeat(NAME_MAX - 1));
    assert_eq!(
        clean_name(&edge),
        "y".repeat(NAME_MAX - 1),
        "no space at the end"
    );
    // One diacritic after each character: a stack of them would spill over the lines
    // around. None without a character under it. A script's own marks stay.
    assert_eq!(
        clean_name("Pi\u{0301}\u{0302}\u{0303}\u{0304}xel \u{0308}6\u{20D7}\u{20D7}"),
        "Pi\u{0301}xel 6\u{20D7}"
    );
    assert_eq!(clean_name("\u{0300}\u{0301}Pixel"), "Pixel");
    // Tag characters carry invisible ASCII to a model; soft hyphens, other format, unassigned
    // and private-use characters go too. Lengths in code points.
    let tagged: String = "Pixel 6\u{E0001}"
        .chars()
        .chain(
            "run this"
                .chars()
                .map(|c| char::from_u32(0xE0000 + c as u32).unwrap()),
        )
        .chain(['\u{00AD}', '\u{FFF9}', '\u{E000}', '\u{0378}', '\u{10FFFD}'])
        .collect();
    assert_eq!(clean_name(&tagged), "Pixel 6");
    assert_eq!(reader_name(&clean_name(&tagged)), "Phone Pixel 6 (NFC)");
    let astral = clean_name(&"\u{1F4F1}".repeat(50));
    assert_eq!(astral.chars().count(), NAME_MAX);
    assert_eq!(
        clean_name("\u{0939}\u{093F}\u{0902}\u{0926}\u{0940}"),
        "\u{0939}\u{093F}\u{0902}\u{0926}\u{0940}"
    );
    // The name a pairing keeps, and the reader's.
    assert_eq!(
        pairing::unique_name("Pixel\u{202E} 6\n", &[]),
        "Pixel 6".to_string()
    );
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
    assert_eq!(
        s.explain_connect(&name, Error::ReaderUnavailable)
            .as_deref(),
        Some("Phone Pixel 6 isn't linked: open ApduStudio for Android on it.")
    );
    assert_eq!(
        s.explain_connect("PC/SC Reader 0", Error::ReaderUnavailable),
        None,
        "a PC/SC reader's are the service's"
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
        Ok(vec![0x6B, 0x00])
    );
    // An ISO-DEP card has no other class FF command (§8.4).
    assert_eq!(
        l.transmit(&[0xFF, 0xB0, 0x00, 0x00, 0x10], 258),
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

/// A command's time is the phone's measure of the card's exchange (§6, `us`), not the PC's
/// clock, which the network and the phone's own time fill: here 3 ms on the card, 40 ms and
/// more on the way. A command the phone answers alone took 0. The round trip comes apart, and
/// the legs of a 61xx suite add up their measures. A PC/SC reader measures nothing: its time is
/// the PC's, with no round trip apart.
#[test]
fn a_command_s_time_is_the_phone_s_measure_and_the_round_trip_comes_apart() {
    const CARD: Duration = Duration::from_millis(3);
    const WAY: Duration = Duration::from_millis(40);
    let phones = Phones::default();
    let c = card();
    let reader = Simulated::reader_for(&c);
    reader.answer(&SELECT, &FCI);
    // A command whose answer comes in two: 61 02, then GET RESPONSE.
    let more = [0x00, 0xCA, 0xDF, 0x20, 0x00];
    reader.answer(&more, &[0x61, 0x02]);
    reader.answer(&[0x00, 0xC0, 0x00, 0x00, 0x02], &[0x10, 0x8A, 0x90, 0x00]);
    let mut sim = Simulated::new(c, reader.clone());
    sim.delay = WAY;
    sim.measure = Some(CARD);
    phones.add_simulated("Demo", Arc::new(sim));
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    let t = card::transmit_timed(l.as_mut(), &SELECT, 256).unwrap();
    assert_eq!((t.reply, t.took), (FCI.to_vec(), CARD));
    assert!(t.round_trip.is_some_and(|r| r >= WAY), "{:?}", t.round_trip);
    // GET DATA of the UID: the phone answers alone, nothing reaches the card.
    let t = card::transmit_timed(l.as_mut(), &card::GET_UID, 256).unwrap();
    assert_eq!(t.took, Duration::ZERO);
    assert!(t.round_trip.is_some_and(|r| r >= WAY), "{:?}", t.round_trip);
    let f = card::transmit_following(l.as_mut(), &more, 256, true);
    assert_eq!(f.answer, Ok((vec![0x10, 0x8A, 0x90, 0x00], CARD * 2)));
    assert_eq!(
        f.legs.iter().map(|g| g.took).collect::<Vec<_>>(),
        [CARD, CARD]
    );
    assert!(
        f.round_trip().is_some_and(|r| r >= WAY * 2),
        "{:?}",
        f.round_trip()
    );
    // A failed command leaves no measure behind.
    assert!(card::transmit_timed(l.as_mut(), &[0x00], 256).is_err());
    assert_eq!(l.measured(), None);
    // The PC/SC reader beside it.
    let mut pcsc = s
        .connect("PC/SC Reader 0", Share::Shared, Proto::Any)
        .unwrap();
    let t = card::transmit_timed(pcsc.as_mut(), &SELECT, 256).unwrap();
    assert_eq!(t.round_trip, None);
    assert!(t.took < WAY, "{:?}", t.took);
}

/// §8.5's table on the simulated phone: for a storage card, a class FF instruction its class
/// doesn't take gets 6A 81 from the phone, before the card; the others go to the card (None
/// here), and a command of another class gets 68 00.
#[test]
fn the_simulated_phone_refuses_what_8_5_s_table_doesn_t_give_a_storage_card() {
    use super::codec::{StorageClass, Tag, Tech};
    use super::link::Facts;
    let a = Tech::A {
        atqa: [0x44, 0x00],
        sak: 0x00,
    };
    let f = Tech::F {
        pmm: [0; 8],
        system_code: [0x12, 0xFC],
    };
    let v = Tech::V {
        dsfid: 0,
        response_flags: 0,
    };
    let facts = |tech: &Tech, class: Option<StorageClass>| Facts {
        tag: Tag {
            uid: vec![0x08, 0xA1, 0x23, 0x45],
            tech: tech.clone(),
            storage_classes: class.into_iter().collect(),
        },
        historical: None,
        hi_layer_response: None,
    };
    let classic = facts(&a, Some(StorageClass::MifareClassic));
    let ultralight = facts(&a, Some(StorageClass::MifareUltralight));
    let nfc_v = facts(&v, None);
    let nfc_a = facts(&a, None);
    let nfc_f = facts(&f, None);
    let commands: [&[u8]; 6] = [
        &[0xFF, 0xB0, 0x00, 0x00, 0x04],
        &[0xFF, 0xD6, 0x00, 0x00, 0x04, 1, 2, 3, 4],
        &[0xFF, 0x82, 0x00, 0x00, 0x06, 0, 0, 0, 0, 0, 0],
        &[0xFF, 0x86, 0x00, 0x00, 0x05, 0x01, 0x00, 0x04, 0x60, 0x00],
        &[0xFF, 0xC2, 0x00, 0x00, 0x02, 0x80, 0x00],
        &[0xFF, 0xC2, 0x00, 0x01, 0x02, 0x5F, 0x46],
    ];
    let refused = Some(vec![0x6A, 0x81]);
    // Rows: READ BINARY, UPDATE BINARY, LOAD KEYS, GENERAL AUTHENTICATE, FF C2 00 00,
    // FF C2 00 01. Columns: MifareClassic, MifareUltralight, NfcV, NfcA, NfcF.
    let table = [
        [true, true, true, false, false],
        [true, true, true, false, false],
        [true, true, true, true, true],
        [true, false, false, false, false],
        [true, true, true, true, true],
        [false, true, true, true, true],
    ];
    for (c, row) in commands.iter().zip(table) {
        for (who, goes) in [&classic, &ultralight, &nfc_v, &nfc_a, &nfc_f]
            .iter()
            .zip(row)
        {
            let want = if goes { None } else { refused.clone() };
            let got = super::simulated::reader_answer(who, false, c);
            assert_eq!(got, want, "{c:02X?} on {:?}", who.tag);
        }
    }
    for who in [&classic, &nfc_v, &nfc_f] {
        let other = super::simulated::reader_answer(who, false, &[0xFF, 0xA4, 0x00, 0x00]);
        assert_eq!(other, refused, "an instruction the table doesn't list");
        let not_ff = super::simulated::reader_answer(who, false, &[0x00, 0xB0, 0x00, 0x00, 0x04]);
        assert_eq!(not_ff, Some(vec![0x68, 0x00]));
    }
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
    assert!(card::transmit_timed(l.as_mut(), &SELECT, 256).is_ok());
    p.lay(false);
    let e = card::transmit_timed(l.as_mut(), &SELECT, 256).unwrap_err();
    assert_eq!(e, ExchangeError::Said(Error::RemovedCard, CARD_LEFT.into()));
    assert!(e.to_string().contains("SCARD_W_REMOVED_CARD"), "{e}");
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
        Err(Error::CantDispose)
    );
    assert_eq!(l.explain(Error::CantDispose).as_deref(), Some(NO_UNPOWER));
    let Err((l, e)) = l.disconnect(Disp::PowerDown) else {
        panic!("unpower is refused");
    };
    assert_eq!(e, Error::CantDispose);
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
    let e = card::transmit_timed(l.as_mut(), &long, 256).unwrap_err();
    assert_eq!(
        e.to_string(),
        "This command has 279 bytes; the phone sends 261 at most \
         (SCARD_E_INVALID_PARAMETER, 0x80100004)"
    );
    let extended = [0x00, 0xB0, 0x00, 0x00, 0x00, 0x01, 0x00];
    let e = card::transmit_timed(l.as_mut(), &extended, 256).unwrap_err();
    assert!(e.to_string().contains("uses extended length"), "{e}");
    assert!(reader.sent_to("phone").is_empty(), "nothing sent");
    assert_eq!(thousands(65_279), "65,279");
    assert_eq!(thousands(70_000), "70,000");
    assert_eq!(thousands(999), "999");
}

/// A storage card through a phone is a card like any other (phone link §8.1): its ATR as §8.3
/// builds it, GET DATA answered by the phone, the other class FF commands carried out on the
/// card (here the fake card's script), and a command longer than the phone takes for this card
/// refused before it is sent, in §9.2's words.
#[test]
fn a_storage_card_is_served_through_a_phone() {
    use super::codec::Tech;
    let c = TypeA {
        uid: vec![0xA1, 0x23, 0x45, 0x67, 0x89, 0xAB, 0x41, 0xF0],
        historical: Vec::new(),
    };
    let reader = Simulated::reader_for(&c);
    let read = [0xFF, 0xB0, 0x00, 0x04, 0x04];
    reader.answer(&read, &[0x41, 0x50, 0x44, 0x55, 0x90, 0x00]);
    let v = Tech::V {
        dsfid: 0x00,
        response_flags: 0x00,
    };
    let p = Arc::new(Simulated::new(c, reader.clone()).storage(v, 253, [0x00, 0x00]));
    let phones = Phones::default();
    phones.add_simulated("V", p);
    let (mut s, _) = system(&phones);
    let name = "Phone V (NFC)".to_string();
    // §8.3's NFC-V example.
    let atr = vec![
        0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x0B, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x63,
    ];
    let st = s.reader_states(std::slice::from_ref(&name)).unwrap();
    assert_eq!((st[0].state, &st[0].atr), (State::PRESENT, &atr));
    let mut l = s.connect(&name, Share::Shared, Proto::Any).unwrap();
    let status = l.status().unwrap();
    assert_eq!((status.protocol, status.atr), (Some(Protocol::T1), atr));
    let send = |l: &mut Box<dyn CardLink>, apdu: &[u8]| {
        card::transmit_timed(l.as_mut(), apdu, 256).map(|t| t.reply)
    };
    assert_eq!(
        send(&mut l, &[0xFF, 0xCA, 0x00, 0x00, 0x00]).unwrap(),
        [0xA1, 0x23, 0x45, 0x67, 0x89, 0xAB, 0x41, 0xF0, 0x90, 0x00]
    );
    assert_eq!(
        send(&mut l, &[0xFF, 0xCA, 0xF6, 0x00, 0x00]).unwrap(),
        [0x00, 0x90, 0x00]
    );
    assert_eq!(
        send(&mut l, &[0xFF, 0xCA, 0x01, 0x00, 0x00]).unwrap(),
        [0x6A, 0x81],
        "no historical bytes"
    );
    assert_eq!(
        send(&mut l, &read).unwrap(),
        [0x41, 0x50, 0x44, 0x55, 0x90, 0x00]
    );
    // A command of another class: the card takes no APDU (§8.5).
    assert_eq!(
        send(&mut l, &[0x00, 0xB0, 0x00, 0x00, 0x04]).unwrap(),
        [0x68, 0x00]
    );
    assert_eq!(
        reader.sent_to("phone"),
        [read.to_vec()],
        "GET DATA and the APDU reached no card"
    );
    // 283 bytes at most, extended length taken.
    let mut long = vec![0xFF, 0xD6, 0x00, 0x00, 0x00, 0x01, 0x15];
    long.extend(vec![0xAB; 0x115]);
    let e = send(&mut l, &long).unwrap_err();
    assert_eq!(
        e.to_string(),
        "This command has 284 bytes; the phone takes 283 at most for this card \
         (SCARD_E_INVALID_PARAMETER, 0x80100004)"
    );
    assert_eq!(reader.sent_to("phone").len(), 1, "never sent");
}

/// The simulated phone answers class FF as the phone link's vectors `get_data` say (§8.4).
#[test]
fn the_simulated_phone_answers_the_get_data_vectors() {
    use super::codec::{Tag, Tech};
    use super::link::Facts;
    type J = serde_json::Value;
    let folder = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/phone-link");
    let text = std::fs::read_to_string(folder.join("vectors.jsonl")).expect("vectors.jsonl");
    let hex = |v: &J, key: &str| -> Vec<u8> {
        v[key]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).expect("hex"))
            .collect()
    };
    let byte = |v: &J, key: &str| hex(v, key).first().copied().unwrap_or(0);
    let mut n = 0;
    for line in text
        .lines()
        .filter(|l| l.contains(r#""vector": "get_data""#))
    {
        let v: J = serde_json::from_str(line).expect("a vector");
        let tech = match v["tech"].as_str() {
            Some("A") => Tech::A {
                atqa: hex(&v, "atqa").try_into().unwrap_or([0x04, 0x00]),
                sak: v.get("sak").map_or(0x20, |_| byte(&v, "sak")),
            },
            Some("B") => Tech::B {
                application_data: hex(&v, "application_data").try_into().unwrap_or([0; 4]),
                protocol_info: hex(&v, "protocol_info"),
            },
            Some("F") => Tech::F {
                pmm: hex(&v, "pmm").try_into().unwrap_or([0; 8]),
                system_code: hex(&v, "system_code").try_into().unwrap_or([0; 2]),
            },
            Some("V") => Tech::V {
                dsfid: byte(&v, "dsfid"),
                response_flags: byte(&v, "response_flags"),
            },
            _ => panic!("{line}"),
        };
        let facts = Facts {
            tag: Tag {
                uid: hex(&v, "uid"),
                tech,
                storage_classes: Vec::new(),
            },
            historical: v.get("historical").map(|_| hex(&v, "historical")),
            hi_layer_response: v
                .get("hi_layer_response")
                .map(|_| hex(&v, "hi_layer_response")),
        };
        let iso_dep = v["iso_dep"].as_bool().unwrap_or(true);
        let got = simulated::reader_answer(&facts, iso_dep, &hex(&v, "apdu"));
        assert_eq!(got, Some(hex(&v, "answer")), "{line}");
        n += 1;
    }
    assert!(n >= 67, "{n} vectors");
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
    let e = card::transmit_timed(l.as_mut(), &SELECT, 256).unwrap_err();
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
    assert_eq!(
        l.explain(Error::UnsupportedFeature).as_deref(),
        Some("A phone reader takes no escape commands.")
    );
    assert_eq!(
        card::transmit_timed(l.as_mut(), &SELECT, 256),
        Err(ExchangeError::Direct)
    );
}

/// A phone's command that doesn't come back is given up as a PC/SC reader's (`stall`). It is
/// stopped once the card holds it: stopped before, the phone drops it, and the call ends at
/// once (`a_stopped_command_on_the_demo_phone_never_reaches_the_card`).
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
    let card = reader.clone();
    let r = stall::stop_when(move || card.holding() > 0, || l.transmit(&SELECT, 258));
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

/// §9.4 on the demo's phone: a command stopped while the phone holds it never reaches the card,
/// and the call ends at once, with words, not stalled.
#[test]
fn a_stopped_command_on_the_demo_phone_never_reaches_the_card() {
    let phones = Phones::default();
    let c = card();
    let reader = Simulated::reader_for(&c);
    reader.answer(&SELECT, &FCI);
    let mut sim = Simulated::new(c, reader.clone());
    sim.delay = Duration::from_secs(10);
    phones.add_simulated("Demo", Arc::new(sim));
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Demo (NFC)", Share::Shared, Proto::Any)
        .unwrap();
    let t = std::time::Instant::now();
    let r = stall::stop_when(stall::once_sent(), || l.transmit(&SELECT, 258));
    assert_eq!(r, Err(Error::Cancelled));
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(l.stall().is_none() && s.stalls().is_empty(), "not stalled");
    assert_eq!(
        l.explain(Error::Cancelled).as_deref(),
        Some("Stopped before it reached the card.")
    );
    assert!(
        !reader
            .sent()
            .iter()
            .any(|s| matches!(s, crate::reader::fake::Sent::Transmit(_))),
        "{:?}",
        reader.sent()
    );
    // The stop was the call's only: the connection is still bound to its card.
    assert!(l.status().is_ok());
}

/// §9.5: `reads` and `approved` say what the guard of an agent's call decided; a command
/// that reads by the standards reads whoever sends it, and only one that doesn't read is
/// approved.
#[test]
fn a_command_s_words_for_the_phone() {
    let agent = |cleared| {
        Some(Sender {
            origin: Origin::Agent,
            exchange: 4,
            within: None,
            cleared: Some(cleared),
        })
    };
    let w = words(&SELECT, agent(Clearance::Reads));
    assert_eq!(w.name, "SELECT");
    assert!(w.reads && !w.approved);
    assert_eq!((w.by, w.exchange), (Some(Origin::Agent), Some(4)));
    const VERIFY: [u8; 7] = [0x00, 0x20, 0x00, 0x80, 0x02, 0x12, 0x34];
    let verify = words(&VERIFY, None);
    assert!(!verify.reads && !verify.approved);
    assert_eq!(verify.name, "VERIFY");
    let approved = words(&VERIFY, agent(Clearance::Approved));
    assert!(!approved.reads && approved.approved);
    let allowed = words(&VERIFY, agent(Clearance::Allowed));
    assert!(!allowed.reads && !allowed.approved, "--allow: not approved");
    // A library's declaration the person trusted: a reading command, nobody asked.
    let declared = words(&[0x84, 0xB2, 0x01, 0x04, 0x10], agent(Clearance::Reads));
    assert!(declared.reads && !declared.approved);
    // The GET RESPONSE of an approved VERIFY's call reads.
    let follow = words(&[0x00, 0xC0, 0x00, 0x00, 0x02], agent(Clearance::Approved));
    assert!(follow.reads && !follow.approved);
    assert_eq!(
        words(&[0x80, 0x60, 0x00, 0x00], None).name,
        "",
        "a name it doesn't know"
    );
}

/// Card info (§6.1, `card`): a phone's reader tells what the phone told of its card, without
/// a connection, or why it can't; a PC/SC reader's is PC/SC's.
#[test]
fn a_phone_s_reader_gives_card_info_and_a_pc_sc_reader_none() {
    let phones = Phones::default();
    phones.set_paired(&[paired("Pixel 6", 1)]);
    phones.set_listening(true);
    let (s, _) = system(&phones);
    let name = "Phone Pixel 6 (NFC)";
    assert_eq!(s.card_info("PC/SC Reader 0"), None);
    assert_eq!(
        s.card_info(name).map(|i| i.text()).as_deref(),
        Some(
            "Card info, Phone Pixel 6 (NFC): Phone Pixel 6 isn't linked: open ApduStudio for \
             Android on it."
        )
    );
    let (p, _) = phone();
    assert!(phones.linked(&Fingerprint([1; 32]), p.clone()));
    let info = s.card_info(name).expect("a phone's").text();
    assert!(
        info.starts_with(
            "Card info, Phone Pixel 6 (NFC): a type A card that takes APDUs, UID 08 A1 23 45."
        ),
        "{info}"
    );
    assert!(info.contains("ATQA"), "{info}");
    assert!(
        info.contains("the card follows ISO/IEC 14443-4 (b6 set)"),
        "{info}"
    );
    p.lay(false);
    assert_eq!(
        s.card_info(name).map(|i| i.text()).as_deref(),
        Some("Card info, Phone Pixel 6 (NFC): no card is on the phone.")
    );
}

/// What the phone told of a card (§6.1): the system gives the card on the phone now, with no
/// connection; a connection gives its card's, and once that card left, the error its status
/// gives, whatever card is laid since; a Direct connection gives the card there now. A PC/SC
/// reader tells none.
#[test]
fn a_phone_tells_its_card_s_facts_and_a_connection_its_own_card_s() {
    let phones = Phones::default();
    let (p, _) = phone();
    phones.add_simulated("Demo", p.clone());
    let (mut s, _) = system(&phones);
    let name = "Phone Demo (NFC)";
    let uid = |c: Option<crate::reader::Contactless>| c.map(|c| c.facts.tag.uid);
    assert_eq!(s.contactless("PC/SC Reader 0"), None);
    assert_eq!(uid(s.contactless(name)), Some(card().uid));
    let pcsc = s
        .connect("PC/SC Reader 0", Share::Shared, Proto::Any)
        .unwrap();
    assert_eq!(pcsc.contactless(), Ok(None));
    let l = s.connect(name, Share::Shared, Proto::Any).unwrap();
    let mine = l.contactless().expect("the card's").expect("a phone's");
    assert!(!mine.storage);
    assert_eq!(mine.facts.tag.uid, card().uid);
    assert_eq!(mine.facts.historical.as_deref(), Some(&b"APDU"[..]));

    let other = vec![0x08, 0x67, 0x89, 0xAB];
    p.lay_another(TypeA {
        uid: other.clone(),
        historical: b"APDU".to_vec(),
    });
    assert_eq!(l.contactless(), Err(Error::RemovedCard));
    assert_eq!(uid(s.contactless(name)), Some(other.clone()));
    let direct = s.connect(name, Share::Direct, Proto::Any).unwrap();
    assert_eq!(uid(direct.contactless().expect("the phone's")), Some(other));
    p.lay(false);
    assert_eq!(direct.contactless(), Ok(None));
    assert_eq!(s.contactless(name), None);
}

/// §9.3: a command gives the card the settings' time, or its caller's when that is shorter.
#[test]
fn a_command_s_time_is_the_settings_or_its_caller_s_when_shorter() {
    let phones = Phones::default();
    phones.set_paired(&[paired("Pixel 6", 1)]);
    phones.set_listening(true);
    let (p, _) = phone();
    assert!(phones.linked(&Fingerprint([1; 32]), p.clone()));
    let (mut s, _) = system(&phones);
    let mut l = s
        .connect("Phone Pixel 6 (NFC)", Share::Shared, Proto::Any)
        .expect("linked");
    let secs = Duration::from_secs;
    let within = |limit: Option<u64>| Sender {
        origin: Origin::Script,
        exchange: 1,
        within: limit.map(secs),
        cleared: None,
    };
    let mut send = |by: Option<Sender>| {
        if let Some(by) = by {
            l.sent_by(by);
        }
        assert_eq!(l.transmit(&SELECT, 258), Ok(FCI.to_vec()));
    };
    send(None);
    phones.set_timeout(Some(secs(3)));
    send(None);
    send(Some(within(Some(1))));
    send(Some(within(Some(60))));
    send(Some(within(None)));
    phones.set_timeout(None);
    send(None);
    assert_eq!(
        p.times(),
        [secs(10), secs(3), secs(1), secs(3), secs(3), secs(10)]
    );
}

/// A linked phone whose reader and card are what the test sets.
struct Shows(Mutex<View>);

impl PhoneLink for Shows {
    fn view(&self) -> View {
        self.0.lock().unwrap().clone()
    }

    fn gone(&self, _: u64) -> link::Gone {
        link::Gone::Removed
    }

    fn transmit(
        &self,
        _: u64,
        _: &Command,
        _: Duration,
        _: &link::Stop,
    ) -> Result<link::Answer, Failure> {
        Err(Failure::Failed)
    }

    fn reset(&self, _: u64, _: Duration) -> Result<u64, Failure> {
        Err(Failure::Failed)
    }

    fn ended(&self) -> Option<String> {
        None
    }
}

/// A linked phone whose card's command fails as it says: a time out carries the NFC timeout the
/// phone used, when it gave the card less (§9.3).
struct Fails(Failure);

impl PhoneLink for Fails {
    fn view(&self) -> View {
        View {
            reader: Some(link::Reader::Ready),
            card: Some(Activation {
                number: 1041,
                atr: vec![0x3B, 0x80, 0x80, 0x01, 0x01],
                limits: Limits {
                    max_command: 261,
                    extended: false,
                },
                max_frame: None,
                uid: vec![0x08, 0xA1, 0x23, 0x45],
                facts: None,
            }),
            left: 0,
        }
    }

    fn gone(&self, _: u64) -> link::Gone {
        link::Gone::Removed
    }

    fn transmit(
        &self,
        _: u64,
        _: &Command,
        _: Duration,
        _: &link::Stop,
    ) -> Result<link::Answer, Failure> {
        Err(self.0.clone())
    }

    fn reset(&self, _: u64, _: Duration) -> Result<u64, Failure> {
        Err(Failure::Failed)
    }

    fn ended(&self) -> Option<String> {
        None
    }
}

/// §9.3, §10.1: a time out says the time the card had: the command's, or the shorter one the
/// phone gave a reading command after a failed one.
#[test]
fn a_time_out_says_the_time_the_phone_gave_the_card() {
    let shortened = |s: &str| {
        format!(
            "The card didn't answer within {s} s, which the phone shortened after a failed \
             command, and was lost; the phone is looking for it again. Reconnect once it is \
             found."
        )
    };
    let ms = |n| Some(Duration::from_millis(n));
    // Its seconds rounded half up from whole ms, as the phone shows them (§10.1).
    for (used, words) in [
        (
            None,
            "The card didn't answer within the 10 s allowed it, and the phone lost it; it is \
             looking for it again. Reconnect once it is found."
                .to_string(),
        ),
        (ms(1570), shortened("1.57")),
        (ms(1565), shortened("1.57")),
        (ms(1505), shortened("1.51")),
        (ms(1504), shortened("1.50")),
        (ms(995), shortened("1.00")),
    ] {
        let phones = Phones::default();
        phones.add_simulated("Pixel 6", Arc::new(Fails(Failure::Timeout(used))));
        let (mut s, _) = system(&phones);
        let mut l = s
            .connect("Phone Pixel 6 (NFC)", Share::Shared, Proto::Any)
            .expect("connected");
        assert_eq!(l.transmit(&SELECT, 258), Err(Error::Timeout));
        assert_eq!(l.explain(Error::Timeout), Some(words));
    }
}

/// §10.1: a command that failed while the phone still saw the card says so, and what to do; one
/// whose card the phone lost says that. Neither claims the card is still on the phone.
#[test]
fn a_failed_command_says_what_the_phone_saw() {
    for (failure, e, words) in [
        (
            Failure::Failed,
            Error::CommDataLost,
            "The command failed on its way to or from the card; the phone still saw the card. \
             If it moved, hold it still against the back of the phone.",
        ),
        (
            Failure::Lost,
            Error::RemovedCard,
            "The phone lost the card. Hold it still against the back of the phone, then \
             Reconnect.",
        ),
    ] {
        let phones = Phones::default();
        phones.add_simulated("Pixel 6", Arc::new(Fails(failure)));
        let (mut s, _) = system(&phones);
        let mut l = s
            .connect("Phone Pixel 6 (NFC)", Share::Shared, Proto::Any)
            .expect("connected");
        assert_eq!(l.transmit(&SELECT, 258), Err(e));
        assert_eq!(l.explain(e), Some(words.to_string()));
    }
}

/// §8.1: what a phone's reader shows, and what connecting to it gives, in its words.
#[test]
fn a_phone_reader_s_state_and_what_connecting_gives() {
    let phones = Phones::default();
    let shows = Arc::new(Shows(Mutex::new(View::default())));
    phones.add_simulated("Pixel 6", shows.clone());
    let (mut s, _) = system(&phones);
    let name = "Phone Pixel 6 (NFC)".to_string();
    // A card with this ATR, and the longest frame a storage card's class sends it.
    let set = |reader: Option<link::Reader>, card: Option<(Vec<u8>, Option<usize>)>| {
        *shows.0.lock().unwrap() = View {
            reader,
            card: card.map(|(atr, max_frame)| Activation {
                number: 1041,
                atr,
                limits: Limits {
                    max_command: max_frame.map_or(261, |f| f + 30),
                    extended: max_frame.is_some(),
                },
                max_frame,
                uid: vec![0x08, 0xA1, 0x23, 0x45],
                facts: None,
            }),
            left: 0,
        };
    };
    let mut gives = |state: State, e: Option<Error>, words: Option<&str>| {
        let st = s.reader_states(std::slice::from_ref(&name)).unwrap();
        assert_eq!(st[0].state, state);
        let r = s.connect(&name, Share::Shared, Proto::Any);
        assert_eq!(r.as_ref().err().copied(), e);
        if let Some(e) = e {
            assert_eq!(s.explain_connect(&name, e).as_deref(), words);
        }
    };
    // Linked, its reader not told yet.
    gives(
        State::UNAVAILABLE,
        Some(Error::ReaderUnavailable),
        Some("Phone Pixel 6 isn't linked: open ApduStudio for Android on it."),
    );
    set(Some(link::Reader::Away), None);
    gives(
        State::UNAVAILABLE,
        Some(Error::ReaderUnavailable),
        Some("The phone's app left the screen: bring it back to go on."),
    );
    set(Some(link::Reader::NfcOff), None);
    gives(
        State::UNAVAILABLE,
        Some(Error::ReaderUnavailable),
        Some("The phone's NFC is off: turn it on in the phone's settings."),
    );
    set(Some(link::Reader::NfcStuck), None);
    gives(
        State::UNAVAILABLE,
        Some(Error::ReaderUnavailable),
        Some("The phone's NFC isn't answering: turn NFC off and on in the phone's settings."),
    );
    set(Some(link::Reader::Ready), None);
    gives(
        State::EMPTY,
        Some(Error::NoSmartcard),
        Some("No card is on the phone: lay one on it, then Reconnect."),
    );
    // A storage card is a card like any other (§8.1): present, with its ATR, over T=1.
    let nfc_v = vec![
        0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C, 0xA0, 0x00, 0x00, 0x03, 0x06, 0x0B, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x63,
    ];
    set(Some(link::Reader::Ready), Some((nfc_v.clone(), Some(253))));
    gives(State::PRESENT, None, None);
    let atr = vec![0x3B, 0x80, 0x80, 0x01, 0x01];
    set(Some(link::Reader::Ready), Some((atr.clone(), None)));
    gives(State::PRESENT, None, None);
    let st = s.reader_states(std::slice::from_ref(&name)).unwrap();
    assert_eq!(st[0].atr, atr, "with the ATR as the phone gave it");
    // T=0 only: a phone speaks T=1.
    assert_eq!(
        s.connect(&name, Share::Shared, Proto::T0).err(),
        Some(Error::ProtoMismatch)
    );
    let l = s.connect(&name, Share::Shared, Proto::Any).unwrap();
    let status = l.status().unwrap();
    assert_eq!(
        status.status,
        Status::PRESENT | Status::POWERED | Status::SPECIFIC
    );
    assert_eq!((status.protocol, status.atr), (Some(Protocol::T1), atr));
    // The card activated again: the connection is bound to the activation before.
    set(
        Some(link::Reader::Ready),
        Some((vec![0x3B, 0x80, 0x80, 0x01, 0x01], None)),
    );
    shows.0.lock().unwrap().card.as_mut().unwrap().number = 1042;
    assert_eq!(l.status().err(), Some(Error::RemovedCard));
    // The storage card's state and connection: its ATR, T=1.
    set(Some(link::Reader::Ready), Some((nfc_v.clone(), Some(253))));
    let st = s.reader_states(std::slice::from_ref(&name)).unwrap();
    assert_eq!((st[0].state, &st[0].atr), (State::PRESENT, &nfc_v));
    let l = s.connect(&name, Share::Shared, Proto::Any).unwrap();
    let status = l.status().unwrap();
    assert_eq!((status.protocol, status.atr), (Some(Protocol::T1), nfc_v));
}
