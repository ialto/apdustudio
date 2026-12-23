// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! `--demo`: a simulated reader holding a card that answers a few common commands, a second one
//! holding a SAM, a simulated phone holding a contactless card that answers as the first, and a
//! second phone holding a storage card, to try the window without hardware. It is the tests' fake reader; nothing here talks to a real
//! reader or to the network. `examples/demo.apdu` and `examples/js/` are written for it.
//! What it answers is made up and belongs to no real card: an AID of no registered provider
//! (category F of ISO/IEC 7816-5), objects of the private class, ISO/IEC 7816-4's commands.

use std::sync::Arc;

use crate::card::{IOCTL_CCID_ESCAPE, IOCTL_GET_FEATURE_REQUEST};
use crate::reader::fake::FakeSystem;
use crate::reader::phone::codec::Tech;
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
/// The second simulated phone, holding a storage card: its reader is `TAG_READER`.
pub const TAG_PHONE: &str = "Demo 2";
pub const TAG_READER: &str = "Phone Demo 2 (NFC)";
/// Its card: an NFC-V card (ISO/IEC 15693), its UID made up as the phone link's examples are.
pub const TAG_UID: [u8; 8] = [0xA1, 0x23, 0x45, 0x67, 0x89, 0xAB, 0x41, 0xF0];

/// The demo's readers for the window and `apdustudio-cli`: the card's and the SAM's (`system`),
/// then the simulated phones' (`phone`, `tag_phone`), which `phones` lists from now on.
pub fn opener(phones: &Phones) -> SystemOpener {
    phones.add_simulated(PHONE, Arc::new(phone()));
    phones.add_simulated(TAG_PHONE, Arc::new(tag_phone()));
    phone::opener(system().raw_opener(), phones.clone())
}

/// The second simulated phone: an NFC-V storage card, which takes PC/SC's class FF commands
/// as the phone carries them out (`tag`); the phone answers GET DATA itself, and `68 00` to a
/// command of another class, as a phone does.
pub fn tag_phone() -> Simulated {
    let card = TypeA {
        uid: TAG_UID.to_vec(),
        historical: Vec::new(),
    };
    let reader = Simulated::reader_for(&card);
    tag(&reader);
    let v = Tech::V {
        dsfid: 0x00,
        response_flags: 0x00,
    };
    // The longest frame the phones measured send, and no name in the ATR (NN 00 00).
    Simulated::new(card, reader).storage(v, TAG_FRAME, [0x00, 0x00])
}

/// The storage card's blocks, of 4 bytes, and the longest frame its phone sends it.
const TAG_BLOCKS: usize = 8;
const TAG_FRAME: usize = 253;

/// What the storage card's phone answers, as the fake card does, for an NFC-V card made up for
/// ApduStudio: 8 blocks of 4 bytes, "APDU" then 01 02 03 04 and zeros, which UPDATE BINARY
/// writes and the card keeps. The phone's checks come in the order of phone link §8.5 to §8.7;
/// GET DATA and a class other than FF are the simulated phone's own (`reader_answer`).
fn tag(f: &FakeSystem) {
    let mut blocks = [[0u8; 4]; TAG_BLOCKS];
    blocks[0] = *b"APDU";
    blocks[1] = [0x01, 0x02, 0x03, 0x04];
    let blocks = std::sync::Mutex::new(blocks);
    f.respond(move |c| {
        let mut blocks = blocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(match c {
            [0xFF, 0xB0, ..] => read_binary(&blocks[..], c),
            [0xFF, 0xD6, ..] => update_binary(&mut blocks[..], c),
            [0xFF, 0x82, ..] => load_keys(c),
            [0xFF, 0xC2, ..] => transparent(&blocks[..], c),
            // An instruction the phone doesn't carry out for an NFC-V card.
            _ => vec![0x6A, 0x81],
        })
    });
}

/// READ BINARY (§8.5, §8.6): Le bytes from block P1-P2 on, to the end of the memory with Le
/// `00`; a short Le, or an extended one of 256 at most.
fn read_binary(blocks: &[[u8; 4]], c: &[u8]) -> Vec<u8> {
    let le = match c {
        [_, _, _, _, 0x00] => None,
        [_, _, _, _, le] => Some(usize::from(*le)),
        [_, _, _, _, 0x00, hi, lo] => match usize::from(u16::from_be_bytes([*hi, *lo])) {
            n @ 1..=256 => Some(n),
            _ => return vec![0x67, 0x00],
        },
        _ => return vec![0x67, 0x00],
    };
    let first = usize::from(u16::from_be_bytes([c[2], c[3]]));
    let want = le.unwrap_or(256);
    let mut data: Vec<u8> = blocks.iter().skip(first).flatten().copied().collect();
    data.truncate(want);
    let sw = match (data.len(), le) {
        (0, _) => return vec![0x6A, 0x82],
        (_, None) => [0x90, 0x00],
        (n, Some(le)) if n == le => [0x90, 0x00],
        _ => [0x62, 0x82],
    };
    [&data[..], &sw[..]].concat()
}

/// UPDATE BINARY (§8.5, §8.6): block P1-P2, its 4 bytes; a short Lc and its data, no Le.
fn update_binary(blocks: &mut [[u8; 4]], c: &[u8]) -> Vec<u8> {
    let [_, _, p1, p2, lc, data @ ..] = c else {
        return vec![0x67, 0x00];
    };
    if *lc == 0 || data.len() != usize::from(*lc) {
        return vec![0x67, 0x00];
    }
    // The block the card doesn't have answers as a READ BINARY of it would.
    let Some(block) = blocks.get_mut(usize::from(u16::from_be_bytes([*p1, *p2]))) else {
        return vec![0x6A, 0x82];
    };
    if data.len() != block.len() {
        return vec![0x67, 0x00];
    }
    block.copy_from_slice(data);
    vec![0x90, 0x00]
}

/// LOAD KEYS (§8.5): checked, kept by no one: an NFC-V card authenticates nothing.
fn load_keys(c: &[u8]) -> Vec<u8> {
    let [_, _, p1, p2, lc, key @ ..] = c else {
        return vec![0x67, 0x00];
    };
    if *lc == 0 || key.len() != usize::from(*lc) {
        return vec![0x67, 0x00];
    }
    let sw = match () {
        _ if p1 & 0x80 != 0 => [0x69, 0x83],
        _ if p1 & 0x40 != 0 => [0x69, 0x85],
        _ if p1 & 0x20 != 0 => [0x69, 0x87],
        _ if p1 & 0x10 != 0 => [0x6B, 0x00],
        _ if *p2 > 0x0F => [0x69, 0x88],
        _ if key.len() != 6 => [0x69, 0x89],
        _ => [0x90, 0x00],
    };
    sw.to_vec()
}

/// `FF C2` (§8.7): MANAGE SESSION, which changes nothing here, and the transparent exchange,
/// whose frame goes to the card (`tag_frame`). Each answer begins with the generic error status,
/// which names the first object refused by its number.
fn transparent(blocks: &[[u8; 4]], c: &[u8]) -> Vec<u8> {
    let status = |nn: u8, sw: [u8; 2]| vec![0xC0, 0x03, nn, sw[0], sw[1], 0x90, 0x00];
    // P1-P2 before the form: they say which command it is.
    let [_, _, p1, p2, ..] = c else {
        return vec![0x67, 0x00];
    };
    if *p1 != 0x00 || *p2 > 0x03 {
        return vec![0x6B, 0x00];
    }
    if matches!(p2, 0x02 | 0x03) {
        return vec![0x6A, 0x81];
    }
    let data = match crate::iso::parse_command(c) {
        Some(c) if !c.data.is_empty() => c.data,
        _ => return vec![0x67, 0x00],
    };
    // Objects with nothing between them: a 00 or FF where a tag should be isn't one.
    let objects = match crate::tlv::top_level(data) {
        Some(o) if o.iter().all(|o| !matches!(data[o.first], 0x00 | 0xFF)) => o,
        _ => return status(0x00, [0x6A, 0x80]),
    };
    let mut seen = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        let refused = match (p2, o.tag, o.value) {
            _ if seen.contains(&o.tag) => Some([0x6A, 0x81]),
            (0x00, 0x80, v) => (v.len() != 3).then_some([0x67, 0x00]),
            (0x00, 0x81 | 0x82, v) => (!v.is_empty()).then_some([0x67, 0x00]),
            (0x01, 0x95, v) => (!(1..=TAG_FRAME).contains(&v.len())).then_some([0x67, 0x00]),
            (0x01, 0x5F46, v) => (v.len() != 4).then_some([0x67, 0x00]),
            (0x01, 0x90, [0x00, 0x00]) | (0x01, 0x91 | 0x92, [0x00]) => None,
            (0x01, 0x90, [_, _]) | (0x01, 0x91 | 0x92, [_]) => Some([0x6A, 0x81]),
            (0x01, 0x90..=0x92, _) => Some([0x67, 0x00]),
            _ => Some([0x6A, 0x81]),
        };
        if let Some(sw) = refused {
            return status(u8::try_from(i + 1).unwrap_or(0xFF), sw);
        }
        seen.push(o.tag);
    }
    let ok = [0xC0, 0x03, 0x00, 0x90, 0x00];
    if *p2 == 0x00 {
        // MANAGE SESSION: at least one object; the version asked, 1.0 of the supplement.
        if objects.is_empty() {
            return status(0x00, [0x6A, 0x80]);
        }
        let version: &[u8] = if seen.contains(&0x80) {
            &[0x80, 0x03, 0x01, 0x00, 0x00]
        } else {
            &[]
        };
        return [&ok[..], version, &[0x90, 0x00]].concat();
    }
    let Some(at) = objects.iter().position(|o| o.tag == 0x95) else {
        return status(0x00, [0x6A, 0x80]);
    };
    match tag_frame(blocks, objects[at].value) {
        Some(answer) => {
            let length: Vec<u8> = match answer.len() {
                n @ 0..=127 => vec![n as u8],
                n @ 128..=255 => vec![0x81, n as u8],
                n => [&[0x82][..], &(n as u16).to_be_bytes()].concat(),
            };
            [&ok[..], &[0x97], &length, &answer, &[0x90, 0x00]].concat()
        }
        // No answer from the card: the call failed, the frame's object named.
        None => status(u8::try_from(at + 1).unwrap_or(0xFF), [0x64, 0x01]),
    }
}

/// What the card answers a frame, from its flags byte on (ISO/IEC 15693-3): Read Single Block,
/// addressed to its UID or not, its block or the error "not there" (`01 10`); the phone link's
/// example, `02 20 00`, gets `00 41 50 44 55`. None for any other: the card keeps silent.
fn tag_frame(blocks: &[[u8; 4]], frame: &[u8]) -> Option<Vec<u8>> {
    let block = match frame {
        [0x02, 0x20, n] => *n,
        [0x22, 0x20, rest @ ..]
            if rest.len() == TAG_UID.len() + 1 && rest[..TAG_UID.len()] == TAG_UID =>
        {
            rest[TAG_UID.len()]
        }
        _ => return None,
    };
    Some(match blocks.get(usize::from(block)) {
        Some(b) => [&[0x00][..], &b[..]].concat(),
        None => vec![0x01, 0x10],
    })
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
