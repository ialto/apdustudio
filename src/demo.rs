// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `--demo`: a simulated reader holding a card that answers a few common commands, a second one
//! holding a SAM, and a simulated phone holding a contactless card that answers as the first, to
//! try the window without hardware. It is the tests' fake reader; nothing here talks to a real
//! reader or to the network. `examples/demo.apdu` and `examples/js/` are written for it.
//! What it answers is made up and belongs to no real card: an AID of no registered provider
//! (category F of ISO/IEC 7816-5), objects of the private class, ISO/IEC 7816-4's commands.

use std::sync::Arc;

use crate::card::{IOCTL_CCID_ESCAPE, IOCTL_GET_FEATURE_REQUEST};
use crate::reader::fake::FakeSystem;
use crate::reader::phone::simulated::{Simulated, TypeA};
use crate::reader::phone::{self, Phones};
use crate::reader::{Attribute, SystemOpener};

pub const READER: &str = "ApduStudio Demo Reader 0";
pub const ATR: [u8; 13] = [
    0x3B, 0x88, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x77, 0x81, 0x80, 0x00, 0x7F,
];
/// The second reader, holding a SAM (`examples/js/card-and-sam.js`).
pub const SAM_READER: &str = "ApduStudio Demo SAM 0";
/// T=1, historical bytes "SAM".
pub const SAM_ATR: [u8; 8] = [0x3B, 0x83, 0x80, 0x01, 0x53, 0x41, 0x4D, 0x5D];
/// The cryptogram the SAM computes from the card's challenge: made up, as the challenge is.
const CRYPTOGRAM: [u8; 8] = [0x5C, 0x0E, 0x81, 0xF2, 0x39, 0xA7, 0x66, 0x1B];
/// The simulated phone's name, as a phone gives it when paired: its reader is
/// `PHONE_READER`.
pub const PHONE: &str = "Demo";
pub const PHONE_READER: &str = "Phone Demo (NFC)";
/// The phone's card: a random UID (08 first, ISO/IEC 14443-3), historical bytes "APDU".
pub const PHONE_UID: [u8; 4] = [0x08, 0xA1, 0x23, 0x45];
pub const PHONE_HISTORICAL: [u8; 4] = *b"APDU";

/// The demo's readers for the window and `apdustudio-cli`: the card's and the SAM's (`system`),
/// then the simulated phone's (`phone`), which `phones` lists from now on.
pub fn opener(phones: &Phones) -> SystemOpener {
    phones.add_simulated(PHONE, Arc::new(phone()));
    phone::opener(system().raw_opener(), phones.clone())
}

/// The simulated phone: a contactless card of type A whose application answers as the demo
/// card's (`card`); the phone answers PC/SC's GET DATA (FF CA) itself, as a phone does.
pub fn phone() -> Simulated {
    let card = TypeA {
        uid: PHONE_UID.to_vec(),
        historical: PHONE_HISTORICAL.to_vec(),
    };
    let reader = Simulated::reader_for(&card);
    self::card(&reader);
    Simulated::new(card, reader)
}

/// The simulated service: a reader with a card, another with a SAM. Commands are matched on
/// their exact bytes, the usual forms (with or without Le) are there, and VERIFY takes any
/// PIN. Unknown commands get 6D00.
pub fn system() -> FakeSystem {
    let f = FakeSystem::with_card(READER, &ATR);
    f.add_reader(SAM_READER, &SAM_ATR);
    // The SAM computes a cryptogram from the card's challenge (INTERNAL AUTHENTICATE, with or
    // without Le), which the card accepts (`card`).
    let internal = [
        0x00, 0x88, 0x00, 0x00, 0x08, 0x3A, 0x91, 0x0C, 0x5E, 0x77, 0x02, 0xD4, 0x18,
    ];
    let cryptogram = [&CRYPTOGRAM[..], &[0x90, 0x00]].concat();
    f.answer_in(SAM_READER, &internal, &cryptogram);
    f.answer_in(SAM_READER, &[&internal[..], &[0x00]].concat(), &cryptogram);
    card(&f);
    // Reader info: the standard attributes a CCID driver gives, and one part 10 feature.
    f.attribute(Attribute::VendorName, b"ApduStudio\0")
        .attribute(Attribute::VendorIfdType, b"Demo Reader\0")
        .attribute(Attribute::VendorIfdVersion, &0x0100_0000u32.to_le_bytes())
        .attribute(Attribute::VendorIfdSerialNo, b"0000-DEMO\0")
        .attribute(Attribute::ChannelId, &0x0020_0000u32.to_le_bytes())
        .attribute(Attribute::AsyncProtocolTypes, &3u32.to_le_bytes())
        .answer_control(
            IOCTL_GET_FEATURE_REQUEST,
            &[],
            &[&[0x13u8, 4][..], &IOCTL_CCID_ESCAPE.to_be_bytes()].concat(),
        );
    f
}

/// What the demo card answers, scripted onto `f`'s readers (the first one's card, and the
/// phone's): the SAM's own answers are `SAM_READER`'s alone.
fn card(f: &FakeSystem) {
    // The card accepts the SAM's cryptogram (EXTERNAL AUTHENTICATE).
    f.answer(
        &[&[0x00, 0x82, 0x00, 0x00, 0x08][..], &CRYPTOGRAM].concat(),
        &[0x90, 0x00],
    );
    // SELECT the master file.
    let fci = [
        0x6F, 0x0E, 0x84, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01, 0xA5, 0x04, 0x50, 0x02, 0x44,
        0x4D, 0x90, 0x00,
    ];
    // The application's AID: F0, a proprietary one, then "APDU" and 01.
    let aid = [
        0x00, 0xA4, 0x04, 0x00, 0x06, 0xF0, 0x41, 0x50, 0x44, 0x55, 0x01,
    ];
    f.answer(&[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00], &[0x90, 0x00])
        .answer(
            &[0x00, 0xA4, 0x00, 0x00, 0x02, 0x3F, 0x00, 0x00],
            &[0x90, 0x00],
        )
        // SELECT an application by AID, with or without Le: its FCI.
        .answer(&aid, &fci)
        .answer(&[&aid[..], &[0x00]].concat(), &fci)
        // GET CHALLENGE, of 8 bytes (always the same: the SAM's cryptogram is made up for
        // them) or 4.
        .answer(
            &[0x00, 0x84, 0x00, 0x00, 0x08],
            &[0x3A, 0x91, 0x0C, 0x5E, 0x77, 0x02, 0xD4, 0x18, 0x90, 0x00],
        )
        .answer(
            &[0x00, 0x84, 0x00, 0x00, 0x04],
            &[0x3A, 0x91, 0x0C, 0x5E, 0x90, 0x00],
        )
        // READ RECORD 1 of SFI 1: record not found.
        .answer(&[0x00, 0xB2, 0x01, 0x0C, 0x00], &[0x6A, 0x83])
        // SFI 2 holds two records ("Record 1", "Record 2" in a template), then none
        // (examples/js/read-records.js).
        .answer(&[0x00, 0xB2, 0x01, 0x14, 0x00], &record(b'1'))
        .answer(&[0x00, 0xB2, 0x02, 0x14, 0x00], &record(b'2'))
        .answer(&[0x00, 0xB2, 0x03, 0x14, 0x00], &[0x6A, 0x83])
        // GET DATA of a counter, an object of the private class (DF 20): more data waiting
        // (61xx), which GET RESPONSE brings.
        .answer(&[0x80, 0xCA, 0xDF, 0x20, 0x00], &[0x61, 0x05])
        .answer(
            &[0x00, 0xC0, 0x00, 0x00, 0x05],
            &[0xDF, 0x20, 0x02, 0x00, 0x2A, 0x90, 0x00],
        )
        // VERIFY without a PIN asks for the tries left: two.
        .answer(&[0x00, 0x20, 0x00, 0x80], &[0x63, 0xC2])
        // VERIFY with any PIN (P2 80, 1 to 8 bytes): wrong, two tries left. The demo card
        // never counts down, so it never blocks.
        .respond(|c| {
            let pin = c.len() >= 6
                && c[..4] == [0x00, 0x20, 0x00, 0x80]
                && (1..=8).contains(&c[4])
                && usize::from(c[4]) == c.len() - 5;
            pin.then(|| vec![0x63, 0xC2])
        });
}

/// A record of the demo card's SFI 2: "Record n" in a template of the private class (E1,
/// holding 50), then 90 00.
fn record(n: u8) -> Vec<u8> {
    let mut r = vec![0xE1, 0x0A, 0x50, 0x08];
    r.extend(b"Record ");
    r.push(n);
    r.extend([0x90, 0x00]);
    r
}
