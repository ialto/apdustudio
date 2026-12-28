// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The readings: the readers' state, the card's state, the reader's information and the card's
//! (Card info: through a phone, what the phone told of the card; through a PC/SC reader, the
//! ATR and the UID).

use super::*;

impl ApduStudio {
    pub(in crate::app) fn do_get_status(&mut self) {
        if !self.service {
            self.message(NO_SERVICE);
            return;
        }
        if self.readers.is_empty() {
            self.status = self.no_reader();
            return;
        }
        let names = self.readers.clone();
        self.worker.call(
            move |d| {
                d.system
                    .as_mut()
                    .map(|s| (s.reader_states(&names), s.stalls()))
            },
            |app: &mut ApduStudio, r| match r {
                Ok(Some((Ok(states), stalls))) => {
                    let atrs = states
                        .iter()
                        .filter(|st| !st.atr.is_empty())
                        .map(|st| (st.name.clone(), st.atr.clone()))
                        .collect();
                    let fields = card::reader_states_fields(&states, |name| {
                        stalls.iter().find(|b| b.reader == name).map(|b| {
                            format!(
                                "It hasn't answered {}, sent {} ago, which ApduStudio stopped \
                                 waiting for",
                                b.what,
                                card::waited_text(b.since.elapsed())
                            )
                        })
                    });
                    let cards = states
                        .iter()
                        .filter(|st| st.state.contains(reader::State::PRESENT))
                        .count();
                    let readers = match states.len() {
                        1 => "1 reader".to_string(),
                        n => format!("{n} readers"),
                    };
                    let line = format!("Readers' state: {readers}, {cards} with a card.");
                    let title = "As the smart card service gives it (SCardGetStatusChange)";
                    app.tell_tree(line, title, fields, Vec::new(), atrs);
                    app.status = "Readers' state read.".into();
                }
                Ok(Some((Err(e), _))) => app.status = card::error_text(e),
                Ok(None) => app.message(NO_SERVICE),
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    pub(in crate::app) fn do_card_state(&mut self) {
        if !self.need_card() {
            return;
        }
        self.worker.call(
            |d| d.card.as_ref().map(|c| c.status()),
            |app: &mut ApduStudio, r| match r {
                Ok(Some(Ok(st))) => {
                    let s = st.status;
                    let protocol = card::protocol_name(st.protocol);
                    let reader = app
                        .reader
                        .and_then(|i| app.readers.get(i))
                        .cloned()
                        .unwrap_or_default();
                    let atrs = if st.atr.is_empty() {
                        Vec::new()
                    } else {
                        vec![(reader.clone(), st.atr.clone())]
                    };
                    app.tell_tree(
                        format!("Card state, {reader}: {}", card::status_text(s)),
                        "As the smart card service gives it (SCardStatus)",
                        card::card_state_fields(s, &protocol, &st.atr),
                        Vec::new(),
                        atrs,
                    );
                    if let Some(info) = app.card_info.as_mut() {
                        info.protocol = protocol;
                        info.atr = st.atr;
                    }
                    app.status = "Card state read.".into();
                }
                Ok(Some(Err(e))) => {
                    app.card_gone(e);
                    app.status = card::error_text(e);
                }
                Ok(None) => {
                    app.closed();
                    app.need_card();
                }
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    /// Reader info: the reader's standard attributes (SCardGetAttrib) and its PC/SC part 10
    /// features, as a note in the exchanges. PC/SC reads them through a connection: the open
    /// one, or else a direct connection (no card needed) opened for the reading and closed
    /// after it, leaving the card as it is.
    pub(in crate::app) fn do_reader_info(&mut self) {
        let Some(name) = self.reader.and_then(|i| self.readers.get(i)).cloned() else {
            self.message("No reader selected.");
            return;
        };
        let reader = name.clone();
        self.worker.call(
            move |d| -> Result<card::ReaderInfo, Option<reader::Error>> {
                if let Some(l) = d.link() {
                    return Ok(card::reader_info(l));
                }
                let system = d.system.as_mut().ok_or(None)?;
                let mut link = system
                    .connect(&name, Share::Direct, Proto::Any)
                    .map_err(Some)?;
                let mut info = card::reader_info(link.as_mut());
                info.opened_for_it = true;
                let _ = link.disconnect(Disp::Leave);
                Ok(info)
            },
            move |app: &mut ApduStudio, r| match r {
                Ok(Ok(info)) => {
                    let (fields, source) = info.fields();
                    app.tell_tree(info.line(&reader), info.title(), fields, source, Vec::new());
                    app.status = "Reader info read.".into();
                }
                Ok(Err(Some(e))) => app.message(format!(
                    "Reader info: the reader can't be opened without a card (a direct connection): {}",
                    card::error_text(e)
                )),
                Ok(Err(None)) => app.message(NO_SERVICE),
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    /// Card info: what the reader knows of its card. A phone's reader gives what the phone told
    /// of the card it activated, decoded by ISO/IEC 14443-3, with nothing sent and no connection
    /// needed; a PC/SC reader gives what PC/SC part 3 passes on: the connected card's ATR, and
    /// the UID that GET DATA asks the reader for. The log keeps it too.
    pub(in crate::app) fn do_card_info(&mut self) {
        let Some(name) = self.reader.and_then(|i| self.readers.get(i)).cloned() else {
            self.message("No reader selected.");
            return;
        };
        let reader = name.clone();
        self.worker.call(
            move |d| d.system.as_ref().and_then(|s| s.card_info(&name)),
            move |app: &mut ApduStudio, r| match r {
                Ok(Some(info)) => {
                    let text = info.text();
                    let text = text.trim_end();
                    app.log(&format!("info    {}\n", text.replace('\n', "\n        ")));
                    app.tell_card_info(&reader, info);
                    app.status = "Card info read.".into();
                }
                Ok(None) => app.pc_sc_card_info(),
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    /// A reading as one line in the exchanges, with what it read as fields under `title` in the
    /// detail, which shows it at once, and the ATRs decoded below (as a note's text, the values
    /// didn't line up).
    fn tell_tree(
        &mut self,
        line: String,
        title: &str,
        fields: Vec<crate::decode::Field>,
        source: Vec<u8>,
        atrs: Vec<(String, Vec<u8>)>,
    ) {
        let told = crate::app::transcript::Told {
            title: title.to_string(),
            source,
            fields,
        };
        let line = format!("{line}{}", crate::app::transcript::SELECT_HINT);
        let id = self.transcript.note_told(line, told, atrs);
        self.transcript.selected = Some(id);
    }

    /// Card info a reader told: one line in the exchanges, its fields and its ATR decoded in
    /// the detail, which shows it at once (as a note's text, the fields were hard to read);
    /// only the line when it tells why there is nothing to show.
    pub(in crate::app) fn tell_card_info(&mut self, reader: &str, info: reader::Info) {
        if info.fields.is_empty() {
            self.transcript.note(Level::Info, info.line);
            return;
        }
        let atrs = info
            .atr
            .map(|atr| vec![(reader.to_string(), atr)])
            .unwrap_or_default();
        self.tell_tree(info.line, &info.title, info.fields, info.source, atrs);
    }

    /// Card info through a PC/SC reader: the connected card's ATR, then its UID, which GET DATA
    /// asks the reader for (PC/SC part 3).
    fn pc_sc_card_info(&mut self) {
        if !self.need_card() {
            return;
        }
        let reader = self.reader_name();
        let atr = self
            .card_info
            .as_ref()
            .map(|i| i.atr.clone())
            .unwrap_or_default();
        let text = format!(
            "Card info, {reader}: what PC/SC passes on, the ATR and the UID that GET DATA asks \
             the reader for (PC/SC part 3).\nATR {}",
            hex(&atr)
        );
        self.log(&format!("info    {}\n", text.replace('\n', "\n        ")));
        let atrs = if atr.is_empty() {
            Vec::new()
        } else {
            vec![(reader, atr)]
        };
        self.transcript.note_atrs(Level::Info, text, atrs);
        self.do_get_uid();
    }

    /// UID: sends PC/SC part 3's GET DATA (FF CA 00 00 00), which a contactless reader answers
    /// with the card's UID, and says what the answer means.
    pub(in crate::app) fn do_get_uid(&mut self) {
        if !self.need_card() {
            return;
        }
        let max = self.opts.response_buffer;
        self.log(&format!(
            "card    {}\n",
            scenario::hex_spaced(&card::GET_UID)
        ));
        let sender = self.person_sends();
        let number = Some(sender.exchange);
        self.worker.call(
            move |d| match d.link() {
                Some(l) => {
                    l.sent_by(sender);
                    card::transmit_timed(l, &card::GET_UID, max)
                }
                None => Err(ExchangeError::NoCard),
            },
            move |app: &mut ApduStudio, r| match r {
                Ok(Ok(card::Timed {
                    reply: resp,
                    took,
                    round_trip,
                })) => {
                    let uid = card::GET_UID.to_vec();
                    app.show_response(number, Channel::Card, uid, resp.clone(), took, round_trip);
                    app.transcript.note(Level::Info, card::uid_text(&resp));
                }
                Ok(Err(e)) => {
                    app.status = e.to_string();
                    app.transcript.exchange_as(
                        number,
                        Channel::Card,
                        card::GET_UID.to_vec(),
                        Err(app.status.replace('\n', " ")),
                        None,
                        Verdict::Unchecked,
                    );
                }
                Err(e) => app.reader_failed(&e),
            },
        );
    }
}
