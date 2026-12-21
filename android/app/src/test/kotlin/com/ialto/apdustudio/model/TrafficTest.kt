// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.Command
import com.ialto.apdustudio.link.From
import com.ialto.apdustudio.link.LinkLog
import com.ialto.apdustudio.link.Meaning
import com.ialto.apdustudio.link.Outcome
import com.ialto.apdustudio.link.Response
import com.ialto.apdustudio.link.Show
import com.ialto.apdustudio.nfc.Hex
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The link's commands as the faceplate shows them (phone-link.md §9.5), from the link's log. */
class TrafficTest {
    private fun b(hex: String) = Bytes.parse(hex)!!

    private fun command(id: Long, apdu: String = "00 A4 04 00 06 F0 41 50 44 55 01 00", show: Show = Show("SELECT", true, From.SCRIPT, false, id)) =
        Command(id, 1041, b(apdu), 3000, show)

    @Test
    fun aCommandInFlightRunsWithApduStudiosDeadline() {
        val traffic = Traffic.of(LinkLog().sent(command(1), 100))
        val running = traffic.running!!
        assertEquals("SELECT", running.name)
        assertEquals("SCRIPT", running.origin)
        assertEquals(3000, running.deadlineMs)
        assertEquals(100L, running.sentAtMs)
        assertTrue(traffic.exchanges.isEmpty())
    }

    @Test
    fun anAnswerShowsItsDataItsStatusWordAndApduStudiosWords() {
        val log = LinkLog().sent(command(1), 100)
            .answered(Response(1, Outcome.OK, b("6F 08 84 06 F0 41 50 44 55 01 90 00"), 18_000), 120)
            .meant(Meaning(1, "Success"), 131)
        val shown = Traffic.of(log).exchanges.single()
        assertEquals("6F 08 84 06 F0 41 50 44 55 01", Hex.format(shown.response))
        assertEquals(0x9000, shown.sw)
        assertEquals("SUCCESS", shown.meaning)
        assertFalse(shown.error)
        assertEquals(18_000_000L, shown.nanos)
        assertEquals(11L, log.rttMs)
    }

    /** An error by ISO/IEC 7816-4 (SW1 64 to 6F) is in the error colour; a warning isn't. */
    @Test
    fun errorsAreThoseIso7816SaysAre() {
        fun shown(sw: String) = Traffic.of(LinkLog().sent(command(1), 0).answered(Response(1, Outcome.OK, b(sw), 6_000), 6)).exchanges.single()
        assertTrue(shown("6A 82").error)
        assertTrue(shown("67 00").error)
        assertFalse(shown("62 83").error)
        assertFalse(shown("61 10").error)
        // Before ApduStudio's words come, the display shows none.
        assertEquals("", shown("90 00").meaning)
    }

    @Test
    fun theLastCommandLostOrUnansweredIsAFault() {
        val lost = Traffic.of(LinkLog().sent(command(1), 100).answered(Response(1, Outcome.LOST, null, 310_000), 410))
        val fault = lost.fault!!
        assertEquals(1, fault.number)
        assertEquals("SELECT", fault.name)
        assertEquals("00 A4 04 00 06 F0 41 50 44 55 01 00", Hex.format(fault.command))
        // A command with no name of its own: the fault has none to give it a line.
        val unnamed = Traffic.of(LinkLog().sent(command(2, show = Show("", true, From.SCRIPT, false, 2)), 100).answered(Response(2, Outcome.LOST, null, 310_000), 410))
        assertEquals("", unnamed.fault!!.name)
        assertNull(fault.timeoutMs)
        assertEquals(310L, fault.afterMs)
        assertEquals(410L, fault.atMs)
        assertTrue(lost.exchanges.isEmpty())

        val late = Traffic.of(LinkLog().sent(command(1), 100).answered(Response(1, Outcome.TIMEOUT, null, 3_800_000), 3_900))
        assertEquals(3000, late.fault!!.timeoutMs)
        assertFalse(late.fault.shortened)

        // Seconds from whole milliseconds, rounded half up as ApduStudio does (§10.3).
        assertEquals(
            listOf("0.00", "0.00", "0.01", "1.51", "1.57", "1.57", "10.00", "1234.57"),
            listOf(0L, 4, 5, 1_505, 1_565, 1_568, 10_000, 1_234_567).map(Traffic::seconds),
        )

        // Shortened after a failed command, a time out says the NFC timeout used (§9.3).
        val short = LinkLog().sent(command(1), 100).answered(Response(1, Outcome.TIMEOUT, null, 1_570_000, nfcTimeout = 1_568), 1_670)
        assertEquals(1_568, Traffic.of(short).fault!!.timeoutMs)
        assertTrue(Traffic.of(short).fault!!.shortened)
        assertEquals("NO ANSWER WITHIN 1.57 S, SHORTENED AFTER A FAILED COMMAND", Traffic.of(short.sent(command(2), 2_000)).exchanges.single().meaning)

        // Once another command came, the lost one is history, with words of the phone's own.
        val after = Traffic.of(
            LinkLog().sent(command(1), 100).answered(Response(1, Outcome.LOST, null, 310_000), 410).sent(command(2), 2_000),
        )
        assertNull(after.fault)
        val history = after.exchanges.single()
        assertEquals("THE CARD LEFT", history.meaning)
        assertNull(history.sw)
        assertTrue(history.error)
        assertEquals(2, after.running!!.number)

        // Linked again, the fault of the link before is past: no lamp, the exchange in the list.
        val relinked = Traffic.of(
            LinkLog().next(0).sent(command(1), 100).answered(Response(1, Outcome.LOST, null, 310_000), 410).ended().next(5_000),
        )
        assertNull(relinked.fault)
        assertEquals("THE CARD LEFT", relinked.exchanges.single().meaning)

        // A card told since the fault, found again or another, has another number: the fault is past.
        val timedOut = LinkLog().next(0).sent(command(1), 100).answered(Response(1, Outcome.TIMEOUT, null, 10_000_000), 10_100)
        assertNull(Traffic.of(timedOut, toldCard = 1042).fault)
        assertEquals(1, Traffic.of(timedOut, toldCard = 1042).exchanges.size)
        assertEquals(1, Traffic.of(timedOut, toldCard = 1041).fault!!.number)
        assertEquals(1, Traffic.of(timedOut).fault!!.number)
    }

    @Test
    fun aCommandNotSentSaysWhy() {
        fun meaning(outcome: Outcome) = Traffic.of(LinkLog().sent(command(1), 0).answered(Response(1, outcome, null, 0), 0)).exchanges.single().meaning
        assertEquals("NOT SENT: NO CARD", meaning(Outcome.NO_CARD))
        assertEquals("NOT SENT: TOO LONG FOR THIS PHONE", meaning(Outcome.TOO_LONG))
        assertEquals("INTERRUPTED", meaning(Outcome.INTERRUPTED))
        assertEquals("THE PHONE’S NFC DIDN’T ANSWER", meaning(Outcome.NFC_STUCK))
    }

    /** ApduStudio's words are the PC's text: cleaned, a mark at most on each character, cut, in capitals. */
    @Test
    fun theWordsOfThePcAreShownSafely() {
        assertEquals("COMMAND", Traffic.name(Show("", true, From.PERSON, false, 1)))
        assertEquals("GET DATA: THE CARD’S UID", Traffic.name(Show("GET DATA: the card’s UID", true, From.PERSON, false, 1)))
        assertEquals("VERIFY\u0301", Traffic.name(Show("VERIFY" + "\u0301".repeat(30), false, From.AGENT, true, 1)))
        assertEquals(Traffic.NAME_MAX, Traffic.name(Show("A".repeat(100), true, From.SCRIPT, false, 1)).length)
        assertEquals("AGENT · APPROVED IN THE WINDOW", Traffic.origin(Show("VERIFY", false, From.AGENT, true, 1)))
        assertEquals("TYPED IN APDUSTUDIO", Traffic.origin(Show("SELECT", true, From.PERSON, false, 1)))
    }

    /** A meaning for no command, or for one that ended without an answer, changes nothing (§9.1). */
    @Test
    fun aMeaningWithNoAnswerToNameIsIgnored() {
        val log = LinkLog().sent(command(1), 0).answered(Response(1, Outcome.NO_CARD, null, 0), 0)
        assertEquals(log, log.meant(Meaning(1, "Success"), 5).meant(Meaning(9, "Success"), 5))
    }

    @Test
    fun theLogKeepsTheLastHundredCommands() {
        var log = LinkLog()
        for (id in 1L..150L) log = log.sent(command(id), id).answered(Response(id, Outcome.OK, b("90 00"), 1_000), id)
        assertEquals(LinkLog.KEPT, log.exchanges.size)
        assertEquals(51L, log.exchanges.first().command.id)
    }
}
