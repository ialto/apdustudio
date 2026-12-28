// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The readers of a script that uses several (`meta.readers`): the first alias is the
//! connected card, whose link the host keeps; the others are connected at the start of the run
//! and kept here. The window, the terminal and the tests share this.

use super::host::{ReaderInfo, Reconnect};
use crate::card;
use crate::reader::{CardLink, CardSystem, Disp, Proto, Share};

/// How a reader is connected: its name, its share mode and protocol.
#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub name: String,
    pub share: Share,
    pub proto: Proto,
}

/// A reader after the first: its alias, how it is connected, its link (None once the script
/// disconnected it).
pub struct Extra {
    pub alias: String,
    pub conn: Conn,
    pub link: Option<Box<dyn CardLink>>,
}

/// A run's readers.
pub struct Readers {
    /// `meta.readers`; empty: the connected card only.
    pub aliases: Vec<String>,
    /// The connected card's reader.
    pub first: Conn,
    pub extras: Vec<Extra>,
}

/// Which link an alias names.
enum Which {
    First,
    Extra(usize),
}

impl Readers {
    /// The connected card only, until `connect`.
    pub fn new(first: Conn) -> Readers {
        Readers {
            aliases: Vec::new(),
            first,
            extras: Vec::new(),
        }
    }

    /// Connects the readers of `aliases` after the first: `names[i]` is the reader of
    /// `aliases[i + 1]`, connected as the first one is. Two aliases can't share a reader.
    pub fn connect(
        &mut self,
        system: &mut dyn CardSystem,
        aliases: &[String],
        names: &[String],
    ) -> Result<(), String> {
        self.aliases = aliases.to_vec();
        for (i, name) in names.iter().enumerate() {
            let before = std::iter::once(&self.first.name).chain(&names[..i]);
            if let Some(j) = before.into_iter().position(|n| n == name) {
                return Err(format!(
                    "{} and {} are both {name}: each alias needs a reader of its own",
                    aliases[j],
                    aliases[i + 1]
                ));
            }
        }
        for (alias, name) in aliases.iter().skip(1).zip(names) {
            let conn = Conn {
                name: name.clone(),
                share: self.first.share,
                proto: self.first.proto,
            };
            let link = system.connect(name, conn.share, conn.proto).map_err(|e| {
                format!(
                    "{alias} ({name}): {}",
                    card::connect_error_text(system, name, e)
                )
            })?;
            self.extras.push(Extra {
                alias: alias.clone(),
                conn,
                link: Some(link),
            });
        }
        Ok(())
    }

    fn which(&self, alias: Option<&str>) -> Result<Which, String> {
        let Some(a) = alias else {
            return Ok(Which::First);
        };
        if self.aliases.first().is_some_and(|f| f == a) {
            return Ok(Which::First);
        }
        self.extras
            .iter()
            .position(|e| e.alias == a)
            .map(Which::Extra)
            .ok_or_else(|| format!("the run has no reader \"{a}\""))
    }

    /// The link of an alias (None: the first): `first` is the connected card's.
    pub fn link<'a>(
        &'a mut self,
        first: &'a mut Option<Box<dyn CardLink>>,
        alias: Option<&str>,
    ) -> Result<Option<&'a mut dyn CardLink>, String> {
        Ok(match self.which(alias)? {
            Which::First => first.as_deref_mut().map(|l| l as &mut dyn CardLink),
            Which::Extra(i) => self.extras[i]
                .link
                .as_deref_mut()
                .map(|l| l as &mut dyn CardLink),
        })
    }

    /// The reader's name, the card's ATR and what the reader told of it.
    pub fn info(
        &mut self,
        first: &mut Option<Box<dyn CardLink>>,
        alias: Option<&str>,
    ) -> Result<ReaderInfo, String> {
        let name = self.conn(alias)?.name.clone();
        let link = self
            .link(first, alias)?
            .ok_or_else(|| format!("{name}: disconnected (reconnect() connects it again)"))?;
        let atr = link.status().map_err(card::error_text)?.atr;
        let contactless = link.contactless().map_err(card::error_text)?;
        Ok(ReaderInfo {
            name,
            atr,
            contactless,
        })
    }

    /// The reader's name of an alias.
    pub fn name(&self, alias: Option<&str>) -> Result<String, String> {
        Ok(match self.which(alias)? {
            Which::First => self.first.name.clone(),
            Which::Extra(i) => self.extras[i].conn.name.clone(),
        })
    }

    fn conn(&mut self, alias: Option<&str>) -> Result<&mut Conn, String> {
        Ok(match self.which(alias)? {
            Which::First => &mut self.first,
            Which::Extra(i) => &mut self.extras[i].conn,
        })
    }

    /// Connects an alias's reader again: its card reset, unpowered or left first; a reader the
    /// script disconnected is connected anew, then reset or unpowered as asked.
    pub fn reconnect(
        &mut self,
        system: &mut dyn CardSystem,
        first: &mut Option<Box<dyn CardLink>>,
        alias: Option<&str>,
        how: Reconnect,
    ) -> Result<ReaderInfo, String> {
        let conn = self.conn(alias)?;
        let share = how.share.unwrap_or(conn.share);
        let proto = how.proto.unwrap_or(conn.proto);
        let name = conn.name.clone();
        let slot = match self.which(alias)? {
            Which::First => &mut *first,
            Which::Extra(i) => &mut self.extras[i].link,
        };
        // In the connection's words, or the system's: a phone's reader says what to do.
        let failed = |text: String| format!("{name}: {text}");
        match slot {
            Some(link) => link
                .reconnect(share, proto, how.disposition)
                .map_err(|e| failed(card::link_error_text(link.as_ref(), e)))?,
            None => {
                let mut link = system
                    .connect(&name, share, proto)
                    .map_err(|e| failed(card::connect_error_text(system, &name, e)))?;
                if how.disposition != Disp::Leave {
                    link.reconnect(share, proto, how.disposition)
                        .map_err(|e| failed(card::link_error_text(link.as_ref(), e)))?;
                }
                *slot = Some(link);
            }
        }
        let conn = self.conn(alias)?;
        conn.share = share;
        conn.proto = proto;
        self.info(first, alias)
    }

    /// Disconnects an alias's reader; one already disconnected stays so.
    pub fn disconnect(
        &mut self,
        first: &mut Option<Box<dyn CardLink>>,
        alias: Option<&str>,
        disp: Disp,
    ) -> Result<(), String> {
        let name = self.conn(alias)?.name.clone();
        let slot = match self.which(alias)? {
            Which::First => first,
            Which::Extra(i) => &mut self.extras[i].link,
        };
        let Some(link) = slot.take() else {
            return Ok(());
        };
        link.disconnect(disp).map_err(|(link, e)| {
            let text = card::link_error_text(link.as_ref(), e);
            *slot = Some(link);
            format!("{name}: {text}")
        })
    }

    /// Disconnects the readers after the first, at the end of the run. Returns what failed.
    pub fn close(&mut self, disp: Disp) -> Vec<String> {
        let mut failed = Vec::new();
        for e in self.extras.drain(..) {
            if let Some(link) = e.link {
                if let Err((link, err)) = link.disconnect(disp) {
                    failed.push(format!(
                        "{} ({}): {}",
                        e.alias,
                        e.conn.name,
                        card::link_error_text(link.as_ref(), err)
                    ));
                }
            }
        }
        failed
    }

    /// The label of an alias in the report: itself, or "card" when the run has one reader.
    pub fn label(&self, alias: Option<&str>) -> String {
        match alias.or(self.aliases.first().map(String::as_str)) {
            Some(a) => a.to_string(),
            None => "card".into(),
        }
    }

    /// The report's line once the readers are connected: "card is Reader A, ATR 3B ...; sam
    /// is Reader B, ATR 3B ...".
    pub fn connected_text(&mut self, first: &mut Option<Box<dyn CardLink>>) -> String {
        let aliases = self.aliases.clone();
        aliases
            .iter()
            .map(|a| match self.info(first, Some(a)) {
                Ok(i) => format!("{a} is {}, ATR {}", i.name, super::session::hex(&i.atr)),
                Err(e) => format!("{a}: {e}"),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// A disposition as scripts write it: "leave", "reset", "unpower".
pub fn disposition_word(d: Disp) -> &'static str {
    match d {
        Disp::Leave => "leave",
        Disp::Reset => "reset",
        Disp::PowerDown => "unpower",
        Disp::Eject => "eject",
    }
}

/// The report's line after `reconnect()`.
pub fn reconnected_text(label: &str, d: Disp, info: &ReaderInfo) -> String {
    format!(
        "{label} reconnected ({}), ATR {}",
        disposition_word(d),
        super::session::hex(&info.atr)
    )
}

/// The report's line after `disconnect()`.
pub fn disconnected_text(label: &str, d: Disp) -> String {
    format!("{label} disconnected ({})", disposition_word(d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::fake::{FakeSystem, Sent};

    fn conn(name: &str) -> Conn {
        Conn {
            name: name.into(),
            share: Share::Shared,
            proto: Proto::Any,
        }
    }

    #[test]
    fn each_alias_finds_its_own_reader() {
        let f = FakeSystem::with_card("Card Reader", &[0x3B, 0x00]);
        f.add_reader("SAM Reader", &[0x3B, 0x01]);
        let mut sys = f.clone();
        let mut first = Some(
            sys.connect("Card Reader", Share::Shared, Proto::Any)
                .unwrap(),
        );
        let mut r = Readers::new(conn("Card Reader"));
        let aliases = vec!["card".to_string(), "sam".to_string()];
        r.connect(&mut sys, &aliases, &["SAM Reader".into()])
            .unwrap();
        assert_eq!(r.info(&mut first, Some("sam")).unwrap().atr, [0x3B, 0x01]);
        assert_eq!(r.info(&mut first, Some("card")).unwrap().atr, [0x3B, 0x00]);
        assert_eq!(r.info(&mut first, None).unwrap().name, "Card Reader");
        assert!(r
            .info(&mut first, Some("pin"))
            .unwrap_err()
            .contains("no reader \"pin\""));

        r.disconnect(&mut first, Some("sam"), Disp::Leave).unwrap();
        assert!(r
            .info(&mut first, Some("sam"))
            .unwrap_err()
            .contains("disconnected"));
        // Disconnected, then connected anew and reset.
        let again = Reconnect {
            disposition: Disp::Reset,
            share: Some(Share::Exclusive),
            proto: None,
        };
        r.reconnect(&mut sys, &mut first, Some("sam"), again)
            .unwrap();
        assert_eq!(
            f.sent().last(),
            Some(&Sent::Reconnect {
                share: Share::Exclusive,
                proto: Proto::Any,
                disp: Disp::Reset
            })
        );
        assert_eq!(r.extras[0].conn.share, Share::Exclusive);
        assert!(r.close(Disp::Leave).is_empty());
        assert!(r.extras.is_empty());
    }

    #[test]
    fn two_aliases_cannot_share_a_reader() {
        let f = FakeSystem::with_card("Card Reader", &[0x3B, 0x00]);
        let mut sys = f.clone();
        let mut r = Readers::new(conn("Card Reader"));
        let aliases = vec!["card".to_string(), "sam".to_string()];
        let e = r
            .connect(&mut sys, &aliases, &["Card Reader".into()])
            .unwrap_err();
        assert!(e.contains("card and sam are both Card Reader"), "{e}");
    }
}
