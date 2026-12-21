// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import android.nfc.NfcAdapter
import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.CardMessage
import com.ialto.apdustudio.link.CardWord
import com.ialto.apdustudio.link.Cause
import com.ialto.apdustudio.link.Outcome
import com.ialto.apdustudio.link.ReaderMessage
import com.ialto.apdustudio.link.ReaderState
import com.ialto.apdustudio.link.Tech
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A debug build's card checks, set by the extras it was started with, and its log of the cards. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TuningTest {
    /** Without extras, the checks are a release build's: the app's every second, Android's own. */
    @Test
    fun withoutExtrasTheChecksAreARelease() {
        val tuning = Tuning.of(null, null)
        assertEquals(Tuning(), tuning)
        assertEquals(CardEngine.PRESENCE_MS, tuning.checkMs)
        assertEquals("Card checks: the app every 1000 ms (checkMs); Android as it sets it (presenceDelayMs).", tuning.said)
        assertFalse(AndroidNfc.options(null).containsKey(NfcAdapter.EXTRA_READER_PRESENCE_CHECK_DELAY))
    }

    /** The extras set the app's check and Android's, which goes to reader mode. */
    @Test
    fun theExtrasSetBothChecks() {
        val tuning = Tuning.of(3_000, 1_000)
        assertEquals(Tuning(3_000, 1_000), tuning)
        assertEquals("Card checks: the app every 3000 ms (checkMs); Android every 1000 ms (presenceDelayMs).", tuning.said)
        assertEquals(1_000, AndroidNfc.options(tuning.presenceDelayMs).getInt(NfcAdapter.EXTRA_READER_PRESENCE_CHECK_DELAY))
    }

    /** A value out of 50 ms to a minute is left out, and the log says so. */
    @Test
    fun aValueOutOfRangeIsLeftOutAndSaid() {
        val tuning = Tuning.of(10, 60_001)
        assertEquals(CardEngine.PRESENCE_MS, tuning.checkMs)
        assertNull(tuning.presenceDelayMs)
        assertEquals(
            "Card checks: the app every 1000 ms (checkMs); Android as it sets it (presenceDelayMs). " +
                "Ignored, out of 50 to 60000 ms: checkMs 10, presenceDelayMs 60001.",
            tuning.said,
        )
    }

    /**
     * A failed command is a line, with what the check just after it saw; so is each check before
     * a command while the phone is wary of the card, and the command sent after it.
     */
    @Test
    fun eachFailureAndCheckAfterItIsALine() {
        val count = CardCount(Tuning())
        assertEquals(
            listOf(
                "command failed after 187 ms (io): card present, checked in 4 ms -> failed; the card is checked before each command for 2000 ms",
                "command failed after 52 ms (tag_lost): card gone, checked in 3 ms -> lost",
                "command failed after 10004 ms (io) -> timeout",
                "check before a command, 6 ms after the failure: present in 5 ms, the command goes",
                "check before a command, 6 ms after the failure: gone in 5 ms: card out, no_card",
                "check before a command, 6 ms after the failure: the check failed in 5 ms: card out, no_card",
                "check before a command, 6 ms after the failure: no answer within 1000 ms: card out, no_card, reader mode restarted",
                "that command: timeout in 10003 ms",
                "that command: timeout in 1570 ms, its NFC timeout shortened to 1568 ms",
            ),
            listOf(
                CardEngine.Wary.Failed(NfcFailure.IO, 187, CardEngine.Seen.PRESENT, 4, Outcome.FAILED),
                CardEngine.Wary.Failed(NfcFailure.TAG_LOST, 52, CardEngine.Seen.GONE, 3, Outcome.LOST),
                CardEngine.Wary.Failed(NfcFailure.IO, 10_004, null, null, Outcome.TIMEOUT),
                CardEngine.Wary.Check(6, CardEngine.Seen.PRESENT, 5),
                CardEngine.Wary.Check(6, CardEngine.Seen.GONE, 5),
                CardEngine.Wary.Check(6, CardEngine.Seen.FAILED, 5),
                CardEngine.Wary.Check(6, CardEngine.Seen.LATE, 1_000),
                CardEngine.Wary.Sent(Outcome.TIMEOUT, 10_003),
                CardEngine.Wary.Sent(Outcome.TIMEOUT, 1_570, shortenedTo = 1_568),
            ).map(count::wary),
        )
    }

    /** Each card that comes or goes is a line, with the counts so far: the last line holds them. */
    @Test
    fun eachCardComingAndGoingIsCounted() {
        val count = CardCount(Tuning.of(3_000, null))
        val lines = listOf(
            ReaderMessage(ReaderState.READY),
            CardMessage(CardWord.IN, 1041, Cause.ARRIVED, Tech.A, Bytes.parse("08 A1 23 45")),
            CardMessage(CardWord.OUT, 1041),
            CardMessage(CardWord.IN, 1042, Cause.ARRIVED, Tech.A, Bytes.parse("08 A1 23 45")),
            CardMessage(CardWord.OUT, 1042),
            CardMessage(CardWord.OTHER, 1043, tech = Tech.V),
        ).map(count::heard)
        assertEquals(
            listOf(
                null,
                "in 1041 arrived | 1 in, 0 out since the start | app 3000 ms, Android default",
                "out 1041 | 1 in, 1 out since the start | app 3000 ms, Android default",
                "in 1042 arrived | 2 in, 1 out since the start | app 3000 ms, Android default",
                "out 1042 | 2 in, 2 out since the start | app 3000 ms, Android default",
                "other 1043 | 3 in, 2 out since the start | app 3000 ms, Android default",
            ),
            lines,
        )
    }
}
