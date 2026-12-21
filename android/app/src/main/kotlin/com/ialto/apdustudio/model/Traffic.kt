// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.From
import com.ialto.apdustudio.link.LinkExchange
import com.ialto.apdustudio.link.LinkLog
import com.ialto.apdustudio.link.LinkText
import com.ialto.apdustudio.link.Outcome
import com.ialto.apdustudio.link.Show
import java.util.Locale

/**
 * The link's commands as the faceplate shows them (phone-link.md §9.5): the bytes always, with
 * ApduStudio's words for them; the phone acts on none of these words.
 */
data class Traffic(
    val exchanges: List<Exchange> = emptyList(),
    val running: Running? = null,
    /** The last command, when the card left during it or didn't answer in time. */
    val fault: Fault? = null,
) {
    companion object {
        /** The longest name of a command the display shows, in code points. */
        const val NAME_MAX = 40

        /**
         * What [log] shows: the exchanges, the command running, the fault. [toldCard]: the number
         * of the card in place, as told to the links.
         */
        fun of(log: LinkLog, toldCard: Long? = null): Traffic {
            val last = log.exchanges.lastOrNull()
            val response = last?.response
            // A link's fault is its own: after a new link, the one before is shown as past.
            val current = last?.link == log.link
            // So is a card's: once another card is told, the fault is past. A card lost or not
            // answering is out, so a card told since has another number (§8.2).
            val toldAfter = last != null && toldCard != null && toldCard != last.command.card
            return when {
                last == null -> Traffic()
                response == null && current -> Traffic(log.exchanges.dropLast(1).mapNotNull(::exchange), running = running(last))
                response != null && current && !toldAfter && (response.outcome == Outcome.LOST || response.outcome == Outcome.TIMEOUT) ->
                    Traffic(log.exchanges.dropLast(1).mapNotNull(::exchange), fault = fault(last))
                else -> Traffic(log.exchanges.mapNotNull(::exchange))
            }
        }

        private fun exchange(x: LinkExchange): Exchange? {
            val response = x.response ?: return null
            val show = x.command.show
            val answer = response.answer?.toByteArray()
            val ok = response.outcome == Outcome.OK && answer != null && answer.size >= 2
            val sw = if (ok) ((answer[answer.size - 2].toInt() and 0xFF) shl 8) or (answer[answer.size - 1].toInt() and 0xFF) else null
            return Exchange(
                number = number(show),
                name = name(show),
                reads = show.reads,
                // A command that doesn't only read says what it does by its name (§9.5).
                does = null,
                origin = origin(show),
                command = x.command.apdu.toByteArray(),
                response = if (ok) answer.copyOf(answer.size - 2) else ByteArray(0),
                sw = sw,
                meaning = if (sw != null) x.meaning?.let(::words) ?: "" else outcome(response.outcome, response.nfcTimeout ?: x.command.timeout, shortened = response.nfcTimeout != null),
                error = sw == null || isError(sw),
                nanos = response.us * 1000,
                sentAtMs = x.atMs,
                key = ExchangeKey(x.link, x.command.id),
                card = x.command.card,
            )
        }

        private fun running(x: LinkExchange): Running {
            val show = x.command.show
            return Running(number(show), name(show), show.reads, null, origin(show), x.command.apdu.toByteArray(), x.atMs, x.command.timeout)
        }

        private fun fault(x: LinkExchange): Fault {
            val response = x.response!!
            return Fault(
                number = number(x.command.show),
                // Its own name only: the display names a fault, not the command.
                name = words(x.command.show.name),
                command = x.command.apdu.toByteArray(),
                timeoutMs = (response.nfcTimeout ?: x.command.timeout).takeIf { response.outcome == Outcome.TIMEOUT },
                shortened = response.nfcTimeout != null,
                afterMs = response.us / 1000,
                atMs = x.endedAtMs ?: x.atMs,
            )
        }

        private fun number(show: Show): Int = show.exchange.coerceIn(0, Int.MAX_VALUE.toLong()).toInt()

        /** ApduStudio's name for it, as the display writes it; "COMMAND" when it has none. */
        fun name(show: Show): String = words(show.name).ifEmpty { "COMMAND" }

        /** Who sent it, and whether the person approved it in the window. */
        fun origin(show: Show): String = when (show.from) {
            From.PERSON -> "TYPED IN APDUSTUDIO"
            From.SCRIPT -> "SCRIPT"
            From.AGENT -> "AGENT"
        } + if (show.approved) " · APPROVED IN THE WINDOW" else ""

        /** Words from the PC, as the display writes them: cleaned, a mark at most on each character (§5.2), cut, in capitals. */
        private fun words(text: String): String = LinkText.cut(LinkText.shown(text), NAME_MAX).uppercase(Locale.ROOT)

        /** An execution or checking error, by ISO/IEC 7816-4: SW1 from 64 to 6F. */
        private fun isError(sw: Int) = (sw shr 8) in 0x64..0x6F

        /**
         * Whole milliseconds as seconds with two decimals, rounded half up in whole numbers, as
         * ApduStudio writes them: 1 565 ms is 1.57, 1 505 ms 1.51.
         */
        fun seconds(ms: Long): String {
            val cs = (ms.coerceAtLeast(0) + 5) / 10
            return "${cs / 100}.${(cs % 100).toString().padStart(2, '0')}"
        }

        /** The words a time out shortened after a failed command adds (§9.3). */
        const val SHORTENED = ", SHORTENED AFTER A FAILED COMMAND"

        /**
         * What the phone says of a command that ended without the card's answer (§9.6);
         * [shortened]: the phone shortened [timeoutMs], its NFC timeout, after a failed command.
         */
        private fun outcome(outcome: Outcome, timeoutMs: Int, shortened: Boolean): String = when (outcome) {
            Outcome.OK -> "NO STATUS WORD"
            Outcome.LOST -> "THE CARD LEFT"
            Outcome.TIMEOUT -> "NO ANSWER WITHIN ${seconds(timeoutMs.toLong())} S" + if (shortened) SHORTENED else ""
            Outcome.FAILED -> "THE EXCHANGE FAILED"
            Outcome.STALE -> "NOT SENT: THE CARD WAS ACTIVATED AGAIN"
            Outcome.NO_CARD -> "NOT SENT: NO CARD"
            Outcome.TOO_LONG -> "NOT SENT: TOO LONG FOR THIS PHONE"
            Outcome.CANCELLED -> "NOT SENT: CANCELLED"
            Outcome.INTERRUPTED -> "INTERRUPTED"
            Outcome.NFC_STUCK -> "THE PHONE’S NFC DIDN’T ANSWER"
        }
    }
}
