// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.CardMessage
import com.ialto.apdustudio.link.CardWord
import com.ialto.apdustudio.link.Message
import com.ialto.apdustudio.link.Outcome

/**
 * How a debug build checks that a card is still there, as the extras it was started with set
 * it, to measure how often a card laid still is lost. A release build reads no extra.
 *
 * [checkMs]: how often the app asks Android whether the card is there, while no command runs;
 * [presenceDelayMs]: Android's own presence check, reader mode's
 * `EXTRA_READER_PRESENCE_CHECK_DELAY` (null: as Android sets it); [ignored]: the extras given
 * out of [RANGE], left out.
 */
data class Tuning(
    val checkMs: Long = CardEngine.PRESENCE_MS,
    val presenceDelayMs: Int? = null,
    val ignored: List<String> = emptyList(),
) {
    /** The two checks, in short, for each line of the log. */
    val short: String get() = "app $checkMs ms, Android ${presenceDelayMs?.let { "$it ms" } ?: "default"}"

    /** The log's first line: what this run uses, and what it left out. */
    val said: String
        get() = "Card checks: the app every $checkMs ms ($EXTRA_CHECK_MS); Android " +
            (presenceDelayMs?.let { "every $it ms" } ?: "as it sets it") + " ($EXTRA_PRESENCE_DELAY_MS)." +
            if (ignored.isEmpty()) "" else " Ignored, out of ${RANGE.first} to ${RANGE.last} ms: ${ignored.joinToString(", ")}."

    companion object {
        /** The extra that sets [checkMs]: `--ei checkMs 3000`. */
        const val EXTRA_CHECK_MS = "checkMs"

        /** The extra that sets [presenceDelayMs]: `--ei presenceDelayMs 1000`. */
        const val EXTRA_PRESENCE_DELAY_MS = "presenceDelayMs"

        /** What either may be, in milliseconds. */
        val RANGE = 50..60_000

        /** From the extras' values, null when not given. */
        fun of(checkMs: Int?, presenceDelayMs: Int?): Tuning {
            val ignored = mutableListOf<String>()
            fun fit(name: String, value: Int?): Int? = value?.takeIf { it in RANGE }.also { if (value != null && it == null) ignored += "$name $value" }
            return Tuning(fit(EXTRA_CHECK_MS, checkMs)?.toLong() ?: CardEngine.PRESENCE_MS, fit(EXTRA_PRESENCE_DELAY_MS, presenceDelayMs), ignored)
        }
    }
}

/**
 * The cards that came and went since the app started, for a debug build's log: a line for each,
 * with the counts so far, so that the last line of a run holds them.
 */
class CardCount(private val tuning: Tuning) {
    private var came = 0
    private var went = 0

    /** The line to log for [message], if it says a card came or went. */
    fun heard(message: Message): String? {
        if (message !is CardMessage) return null
        val what = when (message.state) {
            CardWord.IN -> "in ${message.card}" + (message.cause?.let { " ${it.word}" } ?: "").also { came++ }
            CardWord.OTHER -> "other ${message.card}".also { came++ }
            CardWord.OUT -> "out ${message.card}".also { went++ }
        }
        return "$what | $came in, $went out since the start | ${tuning.short}"
    }

    /**
     * The line to log for [note]: a command failed, and whether the card was there just after; a
     * check of the card before the next command, and how that command went (§9.3).
     */
    fun wary(note: CardEngine.Wary): String = when (note) {
        is CardEngine.Wary.Failed -> "command failed after ${note.afterMs} ms (${note.failure.name.lowercase()})" +
            (note.seen?.let { ": card ${it.name.lowercase()}, checked in ${note.checkMs} ms" } ?: "") + " -> ${note.outcome.word}" +
            if (note.outcome == Outcome.FAILED && note.failure != NfcFailure.NOT_CONNECTED) {
                "; the card is checked before each command for ${CardEngine.WARY_MS} ms"
            } else {
                ""
            }
        is CardEngine.Wary.Check -> "check before a command, ${note.sinceMs} ms after the failure: " + when (note.seen) {
            CardEngine.Seen.PRESENT -> "present in ${note.checkMs} ms, the command goes"
            CardEngine.Seen.GONE -> "gone in ${note.checkMs} ms: card out, no_card"
            CardEngine.Seen.FAILED -> "the check failed in ${note.checkMs} ms: card out, no_card"
            CardEngine.Seen.LATE -> "no answer within ${CardEngine.WARY_CHECK_MS} ms: card out, no_card, reader mode restarted"
        }
        is CardEngine.Wary.Sent -> "that command: ${note.outcome.word} in ${note.ms} ms" +
            (note.shortenedTo?.let { ", its NFC timeout shortened to $it ms" } ?: "")
    }
}
