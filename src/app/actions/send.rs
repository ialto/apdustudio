// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Sending: the command line, a row (Step), a CCID escape command, and judging their answers.

use super::*;

impl ApduStudio {
    pub(in crate::app) fn check_hex(&mut self, text: &str) -> Option<Vec<u8>> {
        match scenario::parse_hex(text) {
            Ok(b) if b.is_empty() => {
                self.message("Nothing to send: type the bytes in hex.");
                None
            }
            Ok(b) => {
                if b.len() > self.opts.command_buffer {
                    self.message(format!(
                        "The command has {} bytes, more than the command buffer holds ({}). Start ApduStudio with --command-buffer N (up to 65536) to send longer ones.",
                        b.len(),
                        self.opts.command_buffer
                    ));
                    None
                } else {
                    Some(b)
                }
            }
            Err(HexError::NotHex) => {
                self.message("Not hexadecimal: use 0-9, A-F and spaces.");
                None
            }
            Err(HexError::Incomplete) => {
                self.message("An odd number of hex digits: a byte is two digits.");
                None
            }
        }
    }

    /// Records an answer: the exchange (`number`: the one its command took as it went), the
    /// status line and the log.
    pub(super) fn show_response(
        &mut self,
        number: Option<u64>,
        channel: Channel,
        sent: Vec<u8>,
        resp: Vec<u8>,
        d: Duration,
        round_trip: Option<Duration>,
    ) {
        self.status = format!("Answer received ({})", time_taken(d));
        let l = format!("answer  {}{}\n", scenario::hex_spaced(&resp), self.timed(d));
        let id = self.transcript.exchange_as(
            number,
            channel,
            sent,
            Ok(resp),
            Some(d),
            Verdict::Unchecked,
        );
        self.transcript.set_round_trip(id, round_trip);
        self.log(&l);
    }

    /// The person's command about to go: its exchange's number, taken now, and who sends
    /// it, for a reader that shows it (a phone).
    pub(in crate::app) fn person_sends(&self) -> crate::reader::Sender {
        crate::reader::Sender {
            origin: crate::reader::Origin::Person,
            exchange: self.transcript.numbers().take(),
            within: None,
            cleared: None,
        }
    }

    /// The commands sent for one when 61xx or 6Cxx were followed: each as an exchange (the
    /// verdict on the last), then a note with the whole answer, which the detail decodes.
    /// `number` is the one the first took as it went, which the others shared on the reader;
    /// `error` is why the last one failed; `index` is the scenario command (usize::MAX: none).
    pub(in crate::app) fn show_legs(
        &mut self,
        number: Option<u64>,
        legs: &[card::Leg],
        error: Option<String>,
        verdict: Verdict,
        whole: Option<&[u8]>,
        index: usize,
    ) {
        let last = legs.len().saturating_sub(1);
        for (k, leg) in legs.iter().enumerate() {
            let v = if k == last && error.is_none() {
                verdict.clone()
            } else {
                Verdict::Unchecked
            };
            let id = self.transcript.exchange_as(
                number.filter(|_| k == 0),
                Channel::Card,
                leg.sent.clone(),
                Ok(leg.reply.clone()),
                Some(leg.took),
                v,
            );
            self.transcript.set_round_trip(id, leg.round_trip);
        }
        if let Some(e) = error {
            self.transcript.note(
                Level::Error,
                format!("The command sent after it failed: {e}"),
            );
        }
        if let Some(w) = whole {
            let whose = if index == usize::MAX {
                "The answer".to_string()
            } else {
                format!("Command {index}: the answer")
            };
            self.transcript.note_answer(
                Level::Info,
                format!(
                    "{whose}, put together from {} commands: {} data bytes, SW {}",
                    legs.len(),
                    w.len().saturating_sub(2),
                    sw_text(w)
                ),
                w.to_vec(),
            );
        }
    }

    /// Checks the response against the expected one of the list command it came from (`row`).
    /// A list command with no expected answer is judged by its status word, as in a run
    /// (`runner::Mark`); a command typed in the command line isn't judged.
    /// The judgement and its words are a run's (`runner::mismatch`, `runner::unexpected`).
    pub(super) fn check_expected(
        &mut self,
        row: Option<usize>,
        expected: Option<String>,
        resp: &[u8],
    ) {
        let Some(exp) = expected else {
            let Some(i) = row else {
                return;
            };
            let mark = match runner::unexpected(Target::Card, resp) {
                Some((Mark::Failed, problem)) => {
                    self.log(&format!("failed  {problem}\n"));
                    self.transcript.set_last_verdict(Verdict::Failed(problem));
                    Mark::Failed
                }
                Some((mark, problem)) => {
                    self.log(&format!("warning {problem}\n"));
                    mark
                }
                None => Mark::Passed,
            };
            self.set_row_result(i, mark, sw_text(resp));
            return;
        };
        let l = format!("expect  {}\n", exp.trim());
        self.log(&l);
        match runner::mismatch(&exp, resp, Target::Card, false) {
            None => {
                self.transcript.set_last_verdict(Verdict::Passed);
                if let Some(i) = row {
                    self.set_row_result(i, Mark::Passed, sw_text(resp));
                }
            }
            Some(err) => {
                let l = format!("failed  {err}\n");
                self.log(&l);
                self.status = format!("Not the expected answer ({}): {err}", exp.trim());
                self.transcript.set_last_verdict(Verdict::Failed(err));
                if let Some(i) = row {
                    self.set_row_result(i, Mark::Failed, sw_text(resp));
                }
            }
        }
    }

    pub(in crate::app) fn set_row_result(&mut self, i: usize, mark: Mark, short: String) {
        if let Some(slot) = self.row_results.get_mut(i) {
            *slot = Some(RowResult { mark, short });
        }
    }

    /// The scenario row whose command is in the command line unchanged, if any.
    pub(super) fn list_row(&self) -> Option<usize> {
        self.current_list_command().map(|_| self.index)
    }

    pub(in crate::app) fn do_transmit(&mut self) {
        if !self.need_card() {
            return;
        }
        if self
            .current_list_command()
            .map(|c| c.incomplete())
            .unwrap_or(false)
        {
            self.message(format!("Not sent: {}.", crate::runner::PLACEHOLDER));
            return;
        }
        let text = self.command_text.clone();
        let Some(apdu) = self.check_hex(&text) else {
            return;
        };
        let expected = self.current_list_command().and_then(|c| c.expected.clone());
        let row = self.list_row();
        self.log(&format!("card    {}\n", text.trim()));
        let max = self.opts.response_buffer;
        let follow = self.settings.follow_up;
        let sent = apdu.clone();
        let sender = self.person_sends();
        let number = Some(sender.exchange);
        self.worker.call(
            move |d| match d.link() {
                Some(l) => {
                    l.sent_by(sender);
                    card::transmit_following(l, &apdu, max, follow)
                }
                None => card::Followed {
                    legs: Vec::new(),
                    answer: Err(ExchangeError::NoCard),
                },
            },
            move |app: &mut ApduStudio, r| {
                // A card taken out or reset since the connection fails every command: say what
                // to do, as Card state does.
                if let Ok(card::Followed {
                    answer: Err(ExchangeError::Reader(e)),
                    ..
                }) = &r
                {
                    app.card_gone(*e);
                }
                let e = match r {
                    Ok(f) if f.legs.len() > 1 => {
                        // Every command sent is shown; the whole answer is what's checked.
                        let whole = f.answer.as_ref().ok().map(|(a, _)| a.clone());
                        let err = f.answer.as_ref().err().map(ToString::to_string);
                        for (k, leg) in f.legs.iter().enumerate() {
                            let mut l = String::new();
                            if k > 0 {
                                l.push_str(&format!(
                                    "then    {}\n",
                                    scenario::hex_spaced(&leg.sent)
                                ));
                            }
                            l.push_str(&format!(
                                "answer  {}{}\n",
                                scenario::hex_spaced(&leg.reply),
                                app.timed(leg.took)
                            ));
                            app.log(&l);
                        }
                        app.show_legs(
                            number,
                            &f.legs,
                            err.clone(),
                            Verdict::Unchecked,
                            whole.as_deref(),
                            usize::MAX,
                        );
                        match (f.answer, err) {
                            (Ok((whole, d)), _) => {
                                app.status = format!("Answer received ({})", time_taken(d));
                                let l = format!(
                                    "whole   {}{}\n",
                                    scenario::hex_spaced(&whole),
                                    app.timed(d)
                                );
                                app.log(&l);
                                app.check_expected(row, expected, &whole);
                                return;
                            }
                            (Err(_), Some(e)) => {
                                if let Some(i) = row {
                                    app.set_row_result(i, Mark::Failed, "error".into());
                                }
                                app.log(&format!("failed  {}\n", e.replace('\n', " ")));
                                app.status = e;
                                return;
                            }
                            (Err(e), None) => e.to_string(),
                        }
                    }
                    Ok(f) => match f.answer {
                        Ok((resp, d)) => {
                            let round_trip = f.legs.first().and_then(|l| l.round_trip);
                            app.show_response(
                                number,
                                Channel::Card,
                                sent,
                                resp.clone(),
                                d,
                                round_trip,
                            );
                            app.check_expected(row, expected, &resp);
                            return;
                        }
                        Err(e) => e.to_string(),
                    },
                    Err(e) => e.to_string(),
                };
                let line = format!("failed  {}\n", e.replace('\n', " "));
                app.transcript.exchange_as(
                    number,
                    Channel::Card,
                    sent,
                    Err(e.replace('\n', " ")),
                    None,
                    Verdict::Unchecked,
                );
                if let Some(i) = row {
                    app.set_row_result(i, Mark::Failed, "error".into());
                }
                app.status = e;
                app.log(&line);
            },
        );
    }

    /// Sends the command line and remembers it.
    pub(in crate::app) fn send_command_line(&mut self) {
        let text = self.command_text.trim().to_string();
        if !text.is_empty() && self.history.last() != Some(&text) {
            self.history.push(text);
            if self.history.len() > crate::app::MAX_HISTORY {
                self.history.remove(0);
            }
        }
        self.history_pos = None;
        self.do_transmit();
    }

    /// Execute: sends the CCID escape field to the reader, and remembers it.
    pub(in crate::app) fn do_escape(&mut self) {
        let text = self.escape_text.trim().to_string();
        if !text.is_empty() && !self.escape_history.contains(&text) {
            self.escape_history.insert(0, text.clone());
        }
        self.send_escape(text, None);
    }

    /// Step on a script row that goes to the reader: sends it as a CCID escape command and
    /// checks the answer against its expected one, if any.
    pub(in crate::app) fn send_row_to_reader(&mut self, i: usize) {
        let Some(c) = self.scenario.commands.get(i) else {
            return;
        };
        if c.incomplete() {
            self.message(format!("Not sent: {}.", crate::runner::PLACEHOLDER));
            return;
        }
        let text = c.text.trim().to_string();
        self.send_escape(text, Some(i));
    }

    /// Sends `text` to the reader as a CCID escape command (SCardControl). `row` is the script
    /// row it comes from, whose expected answer is checked.
    pub(super) fn send_escape(&mut self, text: String, row: Option<usize>) {
        if !self.need_card() {
            return;
        }
        let Some(bytes) = self.check_hex(&text) else {
            return;
        };
        let expected = row
            .and_then(|i| self.scenario.commands.get(i))
            .and_then(|c| c.expected.clone());
        let max = self.opts.response_buffer;
        let sent = bytes.clone();
        self.worker.call(
            move |d| {
                let known = d.escape;
                let link = d.link()?;
                // Looked up once per connection: the reader's own code, or the system's.
                let code = known.unwrap_or_else(|| card::escape_code(link));
                let t = Instant::now();
                // A refusal in the connection's own words when it has some (a phone's).
                let r = link
                    .control(code.code(), &bytes, max)
                    .map_err(|e| (e, link.explain(e)));
                let elapsed = t.elapsed();
                d.escape = Some(code);
                Some((r, elapsed, known.is_none().then_some(code)))
            },
            move |app: &mut ApduStudio, r| match r {
                Ok(Some((r, d, Some(code)))) => {
                    app.transcript.note(Level::Info, code.describe());
                    app.escaped(r, d, sent, text, row, expected);
                }
                Ok(Some((r, d, None))) => app.escaped(r, d, sent, text, row, expected),
                Ok(None) => {
                    app.closed();
                    app.need_card();
                }
                Err(e) => app.reader_failed(&e),
            },
        );
    }

    /// Records the reader's answer to a CCID escape command, and checks it when it comes from a
    /// script row (`row`) with an expected answer. A reader's answer has no status word: with
    /// nothing expected, any answer passes.
    pub(super) fn escaped(
        &mut self,
        r: Result<Vec<u8>, (reader::Error, Option<String>)>,
        d: Duration,
        sent: Vec<u8>,
        text: String,
        row: Option<usize>,
        expected: Option<String>,
    ) {
        let l = format!("reader  {}\n", text.trim());
        self.log(&l);
        match r {
            Ok(resp) => {
                let mut l = format!("answer  {}{}\n", scenario::hex_spaced(&resp), self.timed(d));
                self.status = format!("Answer received ({})", time_taken(d));
                let mismatch = expected.as_ref().and_then(|e| {
                    l.push_str(&format!("expect  {}\n", e.trim()));
                    runner::mismatch(e, &resp, Target::Reader, false)
                });
                let verdict = match (&expected, &mismatch) {
                    (_, Some(why)) => {
                        l.push_str(&format!("failed  {why}\n"));
                        Verdict::Failed(why.clone())
                    }
                    (Some(_), None) => Verdict::Passed,
                    (None, None) => Verdict::Unchecked,
                };
                if let Some(i) = row {
                    let mark = if mismatch.is_some() {
                        Mark::Failed
                    } else {
                        Mark::Passed
                    };
                    self.set_row_result(i, mark, format!("{} bytes", resp.len()));
                }
                self.transcript
                    .exchange(Channel::Escape, sent, Ok(resp), Some(d), verdict);
                self.log(&l);
            }
            Err((e, said)) => {
                let name = self.reader_name();
                self.status = match &said {
                    Some(words) => card::said_text(e, words),
                    None => card::error_text(e),
                };
                self.transcript.exchange(
                    Channel::Escape,
                    sent,
                    Err(self.status.replace('\n', " ")),
                    None,
                    Verdict::Unchecked,
                );
                if let Some(i) = row {
                    self.set_row_result(i, Mark::Failed, "error".into());
                }
                let l = format!("failed  {}\n", self.status);
                self.log(&l);
                // The hint is a USB reader's driver's: not for a connection that said why.
                let hint = match said {
                    Some(_) => String::new(),
                    None => format!(" {}", card::ESCAPE_HINT),
                };
                self.message(format!(
                    "{name} refused the escape command {}: {}.{hint}",
                    text.trim(),
                    self.status,
                ));
            }
        }
    }
}
