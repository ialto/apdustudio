// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

/**
 * A command of the link, for the phone's screen (phone-link.md §9.5): when it came, its
 * response and the PC's `meaning` once they came. Times are the link's clock, in milliseconds.
 */
data class LinkExchange(
    val command: Command,
    val atMs: Long,
    val response: Response? = null,
    val endedAtMs: Long? = null,
    /** ApduStudio's words for the status word of an `ok` response. */
    val meaning: String? = null,
    /** The link it came on, as [LinkLog.link] numbers them. */
    val link: Int = 0,
)

/**
 * The commands the phone shows, the latest last, and the link's round trip as the phone measures
 * it. They outlive a link: an automatic link to the same PC keeps them (§11.2), in memory only.
 */
data class LinkLog(
    val exchanges: List<LinkExchange> = emptyList(),
    /** From a `response` to the `meaning` that follows it (§9.5), the last one measured. */
    val rttMs: Long? = null,
    /** The link's number on this phone: a request's id starts again at 1 with each link (§9.1). */
    val link: Int = 0,
    /** When the link began, on the link's clock. */
    val sinceMs: Long = 0,
) {
    /** A new link to the same PC, begun [atMs]: its exchanges come after the kept ones, told apart by its number. */
    fun next(atMs: Long) = copy(link = link + 1, rttMs = null, sinceMs = atMs)

    /** The link ended: a command left without its answer goes, as the phone drops its result (§11.2). */
    fun ended() = copy(exchanges = exchanges.filter { it.link != link || it.response != null })

    /** Stop, Forget, another PC: nothing kept, and the links still counted. */
    fun cleared() = LinkLog(link = link)

    /** A command came, and is in flight. */
    fun sent(command: Command, atMs: Long) = copy(exchanges = (exchanges + LinkExchange(command, atMs, link = link)).takeLast(KEPT))

    /** The response to a command went out. */
    fun answered(response: Response, atMs: Long) = change(response.id, { it.response == null }) {
        it.copy(response = response, endedAtMs = atMs)
    }

    /** The PC's words for a response's status word came: one for an unknown command is ignored (§9.1). */
    fun meant(meaning: Meaning, atMs: Long): LinkLog {
        val answered = exchanges.lastOrNull {
            it.link == link && it.command.id == meaning.id && it.response?.outcome == Outcome.OK && it.meaning == null
        }
            ?: return this
        val changed = change(meaning.id, { it === answered }) { it.copy(meaning = meaning.text) }
        return changed.copy(rttMs = answered.endedAtMs?.let { atMs - it } ?: rttMs)
    }

    private fun change(id: Long, which: (LinkExchange) -> Boolean, how: (LinkExchange) -> LinkExchange): LinkLog {
        val index = exchanges.indexOfLast { it.link == link && it.command.id == id && which(it) }
        if (index < 0) return this
        return copy(exchanges = exchanges.toMutableList().also { it[index] = how(it[index]) })
    }

    companion object {
        /** The commands kept for the screen, in memory only: LOG holds them all for reading, the trace its last 10 s. */
        const val KEPT = 100
    }
}
