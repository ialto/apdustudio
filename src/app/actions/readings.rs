// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The readings: the readers' state, the card's state, the reader's information and the UID.

use super::*;

impl ApduStudio {
    pub(in crate::app) fn do_get_status(&mut self) {
        if !self.service {
            self.message(NO_SERVICE);
            return;
        }
        if self.readers.is_empty() {
            self.status = NO_READER.into();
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
                    let mut s = String::from("Readers' state\n");
                    let atrs = states
                        .iter()
                        .filter(|st| !st.atr.is_empty())
                        .map(|st| (st.name.clone(), st.atr.clone()))
                        .collect();
                    for (i, st) in states.iter().enumerate() {
                        s.push_str(&format!(
                            "{}. {}: 0x{:X}\n",
                            i + 1,
                            st.name,
                            st.state.bits()
                        ));
                        s.push_str(&card::reader_state_text(st.state));
                        if !st.atr.is_empty() {
                            s.push_str(&format!("ATR {}\n", scenario::hex_spaced(&st.atr)));
                        }
                        if let Some(b) = stalls.iter().find(|b| b.reader == st.name) {
                            s.push_str(&format!(
                                "Busy: it hasn't answered {}, sent {} ago, which ApduStudio \
                                 stopped waiting for\n",
                                b.what,
                                card::waited_text(b.since.elapsed())
                            ));
                        }
                        s.push('\n');
                    }
                    app.transcript.note_atrs(Level::Info, s.trim_end(), atrs);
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
                    app.transcript.note_atrs(
                        Level::Info,
                        format!(
                            "Card state: {}\nStatus 0x{:X} ({})\nProtocol {}\nATR {}",
                            card::status_text(s),
                            s.bits(),
                            card::status_names(s),
                            protocol,
                            hex(&st.atr)
                        ),
                        if st.atr.is_empty() {
                            Vec::new()
                        } else {
                            vec![(reader, st.atr.clone())]
                        },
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
            |app: &mut ApduStudio, r| match r {
                Ok(Ok(info)) => {
                    app.transcript.note(Level::Info, info.text());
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
        self.worker.call(
            move |d| match d.link() {
                Some(l) => card::transmit(l, &card::GET_UID, max),
                None => Err(ExchangeError::NoCard),
            },
            |app: &mut ApduStudio, r| match r {
                Ok(Ok((resp, d))) => {
                    app.show_response(Channel::Card, card::GET_UID.to_vec(), resp.clone(), d);
                    app.transcript.note(Level::Info, card::uid_text(&resp));
                }
                Ok(Err(e)) => {
                    app.status = e.to_string();
                    app.transcript.exchange(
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
