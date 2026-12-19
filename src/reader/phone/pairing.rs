// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Pairing a phone: ApduStudio shows a QR code (the PC's addresses, its port, the fingerprint
//! of its certificate and a token valid once, for two minutes); the app scans it, connects,
//! checks the fingerprint and sends the token with its own certificate; the person confirms
//! in the window ("Pair Pixel 6?"), and the settings keep the phone's name and fingerprint.
//! Later links authenticate both sides by their fingerprints, with no token.

use std::net::IpAddr;
use std::time::{Duration, Instant, SystemTime};

use super::tls::Fingerprint;

/// How long a pairing's code is valid.
pub const PAIRING_TIME: Duration = Duration::from_secs(120);

/// A phone paired with ApduStudio, as the settings keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
    /// The phone's name, as it gave it ("Pixel 6"); unique among the paired phones.
    pub device: String,
    /// Its certificate's fingerprint.
    pub fingerprint: Fingerprint,
    /// The day it was paired: "2026-12-19".
    pub paired: String,
}

/// A name for a phone newly paired as `device` that no other paired phone has: "Pixel 6",
/// else "Pixel 6 (2)", "Pixel 6 (3)"...
pub fn unique_name(device: &str, paired: &[Paired]) -> String {
    let device = device.trim();
    let device = if device.is_empty() { "Phone" } else { device };
    let taken = |n: &str| paired.iter().any(|p| p.device == n);
    if !taken(device) {
        return device.to_string();
    }
    (2..)
        .map(|i| format!("{device} ({i})"))
        .find(|n| !taken(n))
        .expect("a free name")
}

/// Pairs the phone `device` whose certificate is `fingerprint`, today: a phone paired again
/// (the same certificate) loses its old record. Returns the name it is paired as
/// (`unique_name`).
pub fn add(paired: &mut Vec<Paired>, device: &str, fingerprint: Fingerprint) -> String {
    paired.retain(|p| p.fingerprint != fingerprint);
    let name = unique_name(device, paired);
    paired.push(Paired {
        device: name.clone(),
        fingerprint,
        paired: today(),
    });
    name
}

/// The paired phone `which` names: its name (any case), its reader's name, or its number in
/// the list from 1. None when none matches.
pub fn find(paired: &[Paired], which: &str) -> Option<usize> {
    let which = which.trim();
    paired
        .iter()
        .position(|p| p.device == which || super::reader_name(&p.device) == which)
        .or_else(|| {
            paired
                .iter()
                .position(|p| p.device.eq_ignore_ascii_case(which))
        })
        .or_else(|| {
            which
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=paired.len()).contains(n))
                .map(|n| n - 1)
        })
}

/// Today's date, in UTC: "2026-12-19".
pub fn today() -> String {
    let days = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0);
    let (y, m, d) = civil(days as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The civil date of a count of days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// A pairing that is open: what its QR code carries, and its token, used once.
#[derive(Clone, Debug)]
pub struct Offer {
    /// The PC's local addresses, the likeliest first.
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    /// The fingerprint of ApduStudio's certificate.
    pub pc: Fingerprint,
    pub token: [u8; 16],
    pub opened: Instant,
    /// The token was used: the offer takes no other.
    pub used: bool,
}

/// Why a pairing's token was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No pairing is open.
    None,
    /// The two minutes have passed.
    Expired,
    /// The token was used already.
    Used,
    /// Not this pairing's token.
    Wrong,
}

impl Offer {
    /// A new pairing, with a random token.
    pub fn open(addresses: Vec<IpAddr>, port: u16, pc: Fingerprint) -> Result<Offer, String> {
        let mut token = [0u8; 16];
        getrandom::fill(&mut token).map_err(|e| format!("no random numbers: {e}"))?;
        Ok(Offer {
            addresses,
            port,
            pc,
            token,
            opened: Instant::now(),
            used: false,
        })
    }

    /// How long the code stays valid.
    pub fn remaining(&self) -> Duration {
        PAIRING_TIME.saturating_sub(self.opened.elapsed())
    }

    /// Whether a phone may still pair with it.
    pub fn open_now(&self) -> bool {
        !self.used && !self.remaining().is_zero()
    }

    /// Takes `token`, once: the pairing is then closed to any other.
    pub fn take(&mut self, token: &[u8]) -> Result<(), Refusal> {
        if self.used {
            return Err(Refusal::Used);
        }
        if self.remaining().is_zero() {
            return Err(Refusal::Expired);
        }
        // Compared in a time that doesn't depend on where they differ.
        let same = token.len() == self.token.len()
            && token
                .iter()
                .zip(self.token.iter())
                .fold(0u8, |d, (a, b)| d | (a ^ b))
                == 0;
        if !same {
            return Err(Refusal::Wrong);
        }
        self.used = true;
        Ok(())
    }

    /// What the QR code carries.
    ///
    /// Provisional: the encoding is protocol version 1's (`docs/phone-link.md`), which the
    /// link's codec will follow; until then, the fields the study names, as JSON.
    pub fn code_text(&self) -> String {
        let addresses: Vec<String> = self.addresses.iter().map(|a| a.to_string()).collect();
        serde_json::json!({
            "apdustudio": "pairing (provisional, before docs/phone-link.md v1)",
            "addresses": addresses,
            "port": self.port,
            "fingerprint": self.pc.hex(),
            "token": self.token.iter().map(|b| format!("{b:02X}")).collect::<String>(),
        })
        .to_string()
    }
}

/// A QR code's modules, dark true, by rows, and its width; Err when the text doesn't fit one.
pub fn qr_modules(text: &str) -> Result<(usize, Vec<bool>), String> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .map_err(|e| format!("the pairing code can't be drawn: {e}"))?;
    let width = code.width();
    let modules = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect();
    Ok((width, modules))
}

/// A QR code for a terminal: two rows of modules per line, in block characters, light on
/// dark as a terminal shows it most often, with its quiet zone.
pub fn qr_terminal(text: &str) -> Result<String, String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M)
        .map_err(|e| format!("the pairing code can't be drawn: {e}"))?;
    Ok(code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .quiet_zone(true)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_taken_once_and_only_while_the_pairing_is_open() {
        let pc = Fingerprint([7; 32]);
        let mut o = Offer::open(vec!["192.168.1.20".parse().unwrap()], 47_400, pc).unwrap();
        let token = o.token;
        assert_eq!(o.take(&[0; 16]), Err(Refusal::Wrong));
        assert_eq!(o.take(&token[..15]), Err(Refusal::Wrong));
        assert!(o.open_now());
        assert_eq!(o.take(&token), Ok(()));
        assert_eq!(o.take(&token), Err(Refusal::Used), "once");
        assert!(!o.open_now());

        let mut late = Offer::open(Vec::new(), 1, pc).unwrap();
        late.opened = Instant::now() - PAIRING_TIME - Duration::from_millis(1);
        let token = late.token;
        assert_eq!(late.take(&token), Err(Refusal::Expired));
        assert!(!late.open_now());
    }

    #[test]
    fn a_new_phone_gets_a_name_of_its_own() {
        let p = |n: &str| Paired {
            device: n.into(),
            fingerprint: Fingerprint([0; 32]),
            paired: "2026-12-19".into(),
        };
        assert_eq!(unique_name("Pixel 6", &[]), "Pixel 6");
        assert_eq!(unique_name(" Pixel 6 ", &[p("Pixel 6")]), "Pixel 6 (2)");
        assert_eq!(
            unique_name("Pixel 6", &[p("Pixel 6"), p("Pixel 6 (2)")]),
            "Pixel 6 (3)"
        );
        assert_eq!(unique_name("  ", &[]), "Phone");
    }

    #[test]
    fn a_phone_paired_again_keeps_one_record_and_is_found_by_name_reader_or_number() {
        let mut paired = Vec::new();
        assert_eq!(add(&mut paired, "Pixel 6", Fingerprint([1; 32])), "Pixel 6");
        assert_eq!(
            add(&mut paired, "Pixel 6", Fingerprint([2; 32])),
            "Pixel 6 (2)"
        );
        // The first, paired again: the same certificate, one record, last.
        assert_eq!(add(&mut paired, "Pixel 6", Fingerprint([1; 32])), "Pixel 6");
        assert_eq!(paired.len(), 2);
        assert_eq!(paired[1].fingerprint, Fingerprint([1; 32]));
        assert_eq!(find(&paired, "Pixel 6 (2)"), Some(0));
        assert_eq!(find(&paired, "phone pixel 6 (nfc)"), None);
        assert_eq!(find(&paired, "Phone Pixel 6 (NFC)"), Some(1));
        assert_eq!(find(&paired, "pixel 6"), Some(1));
        assert_eq!(find(&paired, "2"), Some(1));
        assert_eq!(find(&paired, "3"), None);
        assert_eq!(find(&paired, "Galaxy"), None);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_806), (2026, 12, 19));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(today().len(), 10);
    }

    #[test]
    fn the_code_is_drawn_for_the_window_and_the_terminal() {
        let o = Offer::open(
            vec!["192.168.1.20".parse().unwrap(), "fe80::1".parse().unwrap()],
            47_400,
            Fingerprint([0xA1; 32]),
        )
        .unwrap();
        let text = o.code_text();
        let (w, modules) = qr_modules(&text).expect("a code");
        assert_eq!(modules.len(), w * w);
        assert!(w >= 21, "{w}");
        let t = qr_terminal(&text).expect("a code");
        assert!(t.lines().count() >= w / 2, "{t}");
    }
}
