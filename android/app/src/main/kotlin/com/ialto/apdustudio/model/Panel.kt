// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.LowLatency
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.nfc.Antenna
import com.ialto.apdustudio.nfc.CardFacts
import com.ialto.apdustudio.nfc.CardInfo
import com.ialto.apdustudio.nfc.CardState
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.NfcPower
import com.ialto.apdustudio.nfc.ReaderStatus
import com.ialto.apdustudio.nfc.Served
import com.ialto.apdustudio.nfc.label
import java.util.Locale
import kotlin.math.roundToLong

/** What the display shows: the soft keys choose. */
enum class View(val key: String) {
    LIVE("LIVE"),
    CARD("CARD"),
    PHONE("PHONE"),
    LOG("LOG"),
    PCS("PCS"),
    HELP("HELP"),
}

enum class LampColor { GREEN, AMBER, RED }

data class Lamp(val label: String, val on: Boolean, val color: LampColor, val description: String)

/** The large digits: [digits] as seven segments ("18.4", "----", "" for none), and their unit. */
data class Readout(val label: String, val digits: String, val unit: String, val description: String)

enum class BadgeStyle { OUTLINE, FILLED, FAULT }

data class Badge(val text: String, val style: BadgeStyle)

/** One of the three exchanges under the last one, or a row of LOG. */
/** An exchange in a list; [id]: touching it opens the exchange with this request id. */
data class PastRow(
    val name: String,
    val sw: String,
    val time: String,
    val error: Boolean,
    val key: ExchangeKey? = null,
    /** ApduStudio's number for its call, as its window shows it. */
    val number: Int? = null,
    /** What TalkBack reads for the row. */
    val spoken: String = "",
)

/** The display's exchange: the last command, or the one running, or the one lost. */
data class ExchangePanel(
    val readout: Readout,
    val counter: String,
    /** A long command: how much of ApduStudio's deadline has passed, 0 to 1. */
    val deadlineBar: Float?,
    val name: String,
    val badge: Badge?,
    val origin: String,
    val command: String,
    val answer: String,
    val sw: String,
    val meaning: String,
    /** The status word and its meaning in the error colour. */
    val error: Boolean,
    val previous: List<PastRow>,
    /** The card that took it is gone: the exchange is drawn dimmed, as the past it is. */
    val stale: Boolean = false,
    /** What [origin] says, where the display names it: who sent the command, or for a fault what happened. */
    val originKey: String = "FROM",
    /** What a list of the values (large fonts) gives under [originKey], when [origin] would say its name again. */
    val listedOrigin: String? = null,
    /** What [name] is, where the display names it: a command's name, or a fault. */
    val nameKey: String = "COMMAND",
    /** A fault's command, by its name, where the display names its values: [name] says what went wrong. */
    val commandName: String? = null,
    /** Whether a list of the values (large fonts) has the readout's line: not a fault's, which is only dashes. */
    val readoutListed: Boolean = true,
)

/** A past exchange in full, held for reading (LOG), with its place among the held ones. */
data class PastPanel(
    val readout: Readout,
    val counter: String,
    val name: String,
    val badge: Badge?,
    val origin: String,
    /** All the command's bytes, in hex. */
    val command: String,
    /** All the answer's bytes, without the status word, in hex. */
    val answer: String,
    val sw: String,
    val meaning: String,
    val error: Boolean,
    /** How many bytes each way: "COMMAND 12 · ANSWER 0 + SW". */
    val sizes: String,
    /** Its place among the held exchanges, newest first: "6 OF 100". */
    val position: String,
    val positionSpoken: String,
    /** Whether an older, and a newer, held exchange is there to step to. */
    val older: Boolean,
    val newer: Boolean,
)

/** A row of the display; [forget]: touching it asks to forget the PC with this id. */
/** A line of the display; [detail], if any, goes under it, smaller. */
data class KeyValue(val key: String, val value: String, val forget: String? = null, val detail: String? = null)

/** What the display shows besides an exchange. */
sealed interface Content {
    data class ExchangeView(val panel: ExchangePanel) : Content

    data class Rows(
        val title: String,
        val fingerprint: List<String>? = null,
        val rows: List<KeyValue> = emptyList(),
        val antenna: Antenna? = null,
        val note: String? = null,
        /** The rows are the steps of a sequence, numbered by their keys. */
        val numbered: Boolean = false,
    ) : Content

    /** LOG: the exchanges held for reading, newest first; touching one opens it. */
    data class Log(
        val title: String,
        val rows: List<PastRow>,
        val note: String,
        /** The row read last, as listed: the list shows it again. */
        val focus: Int? = null,
    ) : Content

    /** One past exchange in full, and the keys to the ones before and after it. */
    data class Past(val panel: PastPanel) : Content

    data class Message(
        val title: String,
        val text: String,
        val foot: String,
        /** Draw the mark for the card's middle over this antenna. */
        val target: Antenna.Declared? = null,
        val alarm: Boolean = false,
        /**
         * With a [target], how much of [text], from its start, must show under the mark unscrolled
         * for the mark to stay over the antenna; the rest may need scrolling. All of it when null.
         */
        val mustShow: Int? = null,
        /** With a [target]: the words in place of [text] and [foot] when the antenna is above the display: an arrow points up to it. */
        val above: Aside? = null,
        /** With a [target]: the words in place of [text] and [foot] when the antenna is below the display: no mark. */
        val below: Aside? = null,
        /**
         * With a [target]: the words in place of [text] and [foot] when no mark can show over the
         * antenna otherwise: off the screen on a side, the screen's size unknown, no room for it.
         */
        val unplaced: Aside? = null,
    ) : Content

    /** A message's words for where the antenna falls, out of the display. */
    data class Aside(val text: String, val foot: String, val mustShow: Int? = null)
}

enum class BayLook { IN_PLACE, EMPTY, SEARCHING }

data class Bay(val look: BayLook, val title: String, val line1: String, val line2: String)

data class SoftKey(val view: View, val selected: Boolean)

enum class MainStyle { STOP, PLAIN, SCAN }

enum class MainAction { STOP, LINK, PAIR, SCAN, FORGET, NFC_SETTINGS, APP_SETTINGS, NONE }

data class MainKey(val label: String, val sub: String, val style: MainStyle, val action: MainAction, val description: String)

/** One command in the trace: [ageMs] since it was sent, [ms] how long it took. */
data class TraceBar(
    val ageMs: Long,
    val ms: Double,
    val outlined: Boolean,
    val error: Boolean,
    /** The past exchange being read. */
    val marked: Boolean = false,
)

/** The whole faceplate, in words and figures, ready to draw. */
data class Faceplate(
    val status: String,
    val statusRight: String,
    val lamps: List<Lamp>,
    val content: Content,
    val traceRight: String,
    val trace: List<TraceBar>,
    /** No PC: the trace says that nothing is sent to the card. */
    val nothingSent: Boolean,
    val bay: Bay,
    val keys: List<SoftKey>,
    val main: MainKey,
    val keepScreenOn: Boolean,
    /** When something on the faceplate changes by itself next (a lamp's flash ends, the trace moves), or null. */
    val nextChangeMs: Long?,
    /** Before the status, while past exchanges are read: "PAST #126", so that they aren't taken for live. */
    val statusBadge: Badge? = null,
    /** What TalkBack reads for the status line while past exchanges are read, instead of its text. */
    val statusSpoken: String? = null,
    /** The part of the status line cut first when it doesn't fit: the PC's name, before the transport. */
    val statusCut: String? = null,
    /** The exchange being read is older than the trace: the trace is dimmed, the present under a past. */
    val traceDimmed: Boolean = false,
    /** What TalkBack adds to the trace's description while an exchange is read. */
    val traceNote: String? = null,
)

/**
 * Turns the model into what the faceplate shows, at [now]. A pure function, so that each state
 * is tested in words before it is drawn.
 */
object Panel {
    /** A command running longer than this is a long command: HOLD STILL. */
    const val HOLD_AFTER_MS = 500L

    /** TX and RX light this long at least, so that a command of 6 ms is seen. */
    const val FLASH_MS = 100L

    /** The trace's span. */
    const val TRACE_MS = 10_000L

    /** Past this many bytes, the display shows the first ones and the count. */
    const val SHOWN_BYTES = 28

    /** The view the display shows when no soft key was pressed for this state. */
    fun defaultView(model: ReaderModel): View = when {
        model.link is LinkState.Pairing -> View.PCS
        // What the phone told shows first, until the person acts.
        model.notice != null -> View.LIVE
        model.link is LinkState.None && model.reader.card is CardState.InPlace -> View.CARD
        else -> View.LIVE
    }

    /**
     * [review]: the exchanges held when LOG opened, and the one read; LOG without it holds what
     * the link keeps now.
     */
    fun describe(model: ReaderModel, chosen: View?, now: Long, review: Review? = null): Faceplate {
        val link = model.link
        val linked = link is LinkState.Linked
        val pairing = link is LinkState.Pairing
        val reader = model.reader
        // Without a link, LOG has nothing to show: PCS takes its place, and opens pairing.
        // While pairing, HELP takes PHONE's: how to pair.
        val keyViews = when {
            // LIVE leaves pairing; PCS stays where it was, lit.
            pairing -> listOf(View.LIVE, View.CARD, View.HELP, View.PCS)
            linked -> listOf(View.LIVE, View.CARD, View.PHONE, View.LOG)
            else -> listOf(View.LIVE, View.CARD, View.PHONE, View.PCS)
        }
        val view = chosen?.takeIf { it in keyViews } ?: defaultView(model)
        val losses = reader.losses.count { now - it <= 60_000 }
        val reading = if (view == View.LOG) review ?: Review(model.exchanges) else null
        val open = reading?.opened()
        // New since the list was held: by the requests' ids, which go up through the link.
        val newer = reading?.let { r -> r.held.lastOrNull()?.let { last -> model.exchanges.count { it.key > last.key } } ?: model.exchanges.size } ?: 0

        val screenUntil = screenOnUntil(model)
        val content = when (view) {
            View.CARD -> cardRows(model, losses, now)
            View.PHONE -> phoneRows(model, screenUntil?.let { now < it } == true)
            View.LOG -> if (reading != null && open != null) Content.Past(pastPanel(reading, open)) else held(model, reading ?: Review(model.exchanges))
            View.PCS -> if (link is LinkState.Pairing) pcs(link, model.notice, model.phone.model) else live(model, now)
            View.HELP -> helpRows()
            View.LIVE -> live(model, now)
        }

        val flash = flashes(model, now)
        val lamps = listOf(
            Lamp("NFC", reader.readerMode && reader.power == NfcPower.ON && !reader.notAnswering, LampColor.GREEN,
                when {
                    reader.notAnswering -> "NFC lamp off, NFC on but not answering"
                    reader.readerMode -> "NFC on, reader mode"
                    else -> "NFC off"
                }),
            when (link) {
                is LinkState.Linked -> Lamp("LINK", true, LampColor.GREEN, "LINK on, ${link.pc}")
                // Amber while it tries, so that a phone still trying doesn't look like an idle one, the list of PCs shown or not.
                is LinkState.Linking -> Lamp("LINK", true, LampColor.AMBER, "LINK trying, ${link.pc}")
                is LinkState.Pairing if link.linking != null -> Lamp("LINK", true, LampColor.AMBER, "LINK trying, ${link.linking}")
                else -> Lamp("LINK", false, LampColor.GREEN, "LINK off, no PC")
            },
            Lamp("CARD", reader.card is CardState.InPlace, LampColor.AMBER,
                when (reader.card) {
                    is CardState.InPlace -> "CARD on, a card in place"
                    is CardState.Unfit -> "CARD off, this card isn’t passed on"
                    else -> "CARD off, no card"
                }),
            Lamp("TX", flash.tx, LampColor.AMBER, "TX ${onOff(flash.tx)}, command to the card"),
            Lamp("RX", flash.rx, LampColor.AMBER, "RX ${onOff(flash.rx)}, answer from the card"),
            faultLamp(model),
        )

        val trace = if (linked) traceBars(model, now, open?.key) else emptyList()
        val traceDimmed = open != null && trace.none { it.marked }
        // The card's state is the bay's, and no PC the chart's own words: the caption says only how to read it.
        val traceRight = if (linked) "LOG SCALE" else ""

        val nextChange = listOfNotNull(
            flash.endsAtMs,
            if (trace.isNotEmpty() || model.running != null) now + TRACE_TICK_MS else null,
            (reader.card as? CardState.InPlace)?.let { now + 1_000 - (now - it.sinceMs) % 1_000 }?.takeIf { view == View.CARD },
            open?.let { agoChanges(now - it.sentAtMs, now) },
            screenUntil?.takeIf { now < it },
        ).minOrNull()
        val past = reading?.let { pastStatus(it, open, newer, now) }

        return Faceplate(
            status = when (link) {
                is LinkState.Linked -> "LINKED · ${link.pc.uppercase()} · ${link.transport}"
                is LinkState.Linking -> "LINKING · ${link.pc.uppercase()}"
                // The list of PCs, while the phone goes on linking: it links until a code is scanned.
                // Looking at the list is no pairing yet: one starts once a code is scanned.
                is LinkState.Pairing -> link.linking?.let { "LINKING · ${it.uppercase()}" }
                    ?: if (link.stage != null || link.comparison != null) "PAIRING A PC" else "NO PC LINKED"
                is LinkState.None -> "NO PC LINKED"
            },
            statusRight = when {
                newer > 0 -> "+${count(newer)} NEW"
                link is LinkState.Linked -> link.rttMs?.let { "RTT $it MS" } ?: "RTT —"
                reader.power == NfcPower.ABSENT -> "NO NFC"
                reader.notAnswering -> "NFC NOT ANSWERING"
                reader.readerMode -> "NFC ON"
                else -> "NFC OFF"
            },
            lamps = lamps,
            content = content,
            traceRight = traceRight,
            trace = trace,
            nothingSent = !linked,
            bay = bay(model, losses),
            keys = keyViews.map { SoftKey(it, it == view) },
            main = mainKey(model),
            keepScreenOn = screenUntil != null && now < screenUntil,
            nextChangeMs = nextChange,
            statusBadge = past?.badge,
            statusSpoken = past?.spoken,
            statusCut = when (link) {
                is LinkState.Linked -> link.pc.uppercase()
                is LinkState.Linking -> link.pc.uppercase()
                is LinkState.Pairing -> link.linking?.uppercase()
                is LinkState.None -> null
            },
            traceDimmed = traceDimmed,
            traceNote = when {
                open == null -> null
                traceDimmed -> "The exchange you are reading is older than these 10 seconds: the trace is dimmed."
                else -> "The exchange you are reading is marked."
            },
        ).let { if (past != null) it.copy(status = past.text) else it }
    }

    private class PastStatus(val badge: Badge, val text: String, val spoken: String)

    /** The status line while past exchanges are read: a badge that can't pass for the live state. */
    private fun pastStatus(r: Review, open: Exchange?, newer: Int, now: Long): PastStatus? {
        val since = when (newer) {
            0 -> ""
            1 -> " 1 new exchange since."
            else -> " $newer new exchanges since."
        }
        if (open != null) {
            val age = now - open.sentAtMs
            return PastStatus(
                Badge("PAST #${open.number}", BadgeStyle.FILLED),
                "SENT ${ago(age)}",
                "Past exchange ${open.number}, sent ${agoSpoken(age)}: not live.$since",
            )
        }
        val first = r.held.firstOrNull() ?: return null
        val last = r.held.last()
        val range = if (first.number == last.number) "#${last.number}" else "#${first.number}–#${last.number}"
        val spokenRange = if (first.number == last.number) "exchange ${last.number}" else "exchanges ${first.number} to ${last.number}"
        return PastStatus(
            Badge("PAST · $range", BadgeStyle.FILLED),
            "",
            "Past $spokenRange, held while you read: not live.$since" + if (newer > 0) " LOG again brings them in." else "",
        )
    }

    private const val TRACE_TICK_MS = 100L

    private fun onOff(on: Boolean) = if (on) "on" else "off"

    private fun faultLamp(model: ReaderModel): Lamp {
        val on = (model.fault != null && model.reader.card !is CardState.InPlace) || model.reader.notAnswering
        val why = when {
            model.reader.notAnswering -> "the phone’s NFC isn’t answering"
            on -> "the card was lost"
            else -> "no fault"
        }
        return Lamp("FAULT", on, LampColor.RED, "FAULT ${onOff(on)}, $why")
    }

    private class Flash(val tx: Boolean, val rx: Boolean, val endsAtMs: Long?)

    /** TX lights from a command's sending, RX from its answer, each a tenth of a second at least. */
    private fun flashes(model: ReaderModel, now: Long): Flash {
        model.running?.let { return Flash(tx = true, rx = false, endsAtMs = null) }
        val last = model.exchanges.lastOrNull() ?: return Flash(false, false, null)
        val txEnd = maxOf(last.sentAtMs + FLASH_MS, last.answeredAtMs)
        val rxEnd = txEnd + FLASH_MS
        return when {
            now < last.sentAtMs -> Flash(false, false, null)
            now < txEnd -> Flash(tx = true, rx = false, endsAtMs = txEnd)
            now < rxEnd -> Flash(tx = false, rx = true, endsAtMs = rxEnd)
            else -> Flash(false, false, null)
        }
    }

    private fun traceBars(model: ReaderModel, now: Long, marked: ExchangeKey?): List<TraceBar> {
        val bars = model.exchanges.filter { now - it.sentAtMs in 0..TRACE_MS }.map {
            TraceBar(now - it.sentAtMs, it.ms, outlined = !it.reads, error = it.error, marked = it.key == marked)
        }
        val running = model.running?.let {
            TraceBar(now - it.sentAtMs, (now - it.sentAtMs).toDouble(), outlined = !it.reads, error = false)
        }
        return bars + listOfNotNull(running)
    }

    private fun live(model: ReaderModel, now: Long): Content {
        val reader = model.reader
        val link = model.link
        when {
            reader.power == NfcPower.ABSENT -> return Content.Message(
                "NO NFC", "This phone has no NFC: it can’t be a reader for ApduStudio.", "", alarm = true,
            )
            reader.power == NfcPower.OFF -> return Content.Message(
                "NFC IS OFF", "Turn it on to use this phone as a reader. The key below opens the NFC settings.", "AN APP CAN’T TURN NFC ON", alarm = true,
            )
            reader.notAnswering -> return Content.Message(
                "NFC NOT ANSWERING", "The phone’s NFC isn’t answering. Turn NFC off and on in the settings.", "THE APP WAITED 5 S FOR IT", alarm = true,
            )
        }
        if (link is LinkState.Linking) {
            // Not an alarm: the phone goes on trying, which the title says first; what ended the
            // last link is the text's first sentence. The PC's name is the status line's.
            return if (link.cause != null) {
                val foot = when {
                    link.listen -> "ON THE PC: PHONES › LISTEN FOR THE PAIRED PHONES"
                    link.cause != LinkFeed.TRYING_AGAIN -> "THIS PHONE IS TRYING AGAIN"
                    else -> ""
                }
                Content.Message(link.cause, link.note ?: "", foot)
            } else {
                Content.Message("CONNECTING", "To ${link.pc}, on the local network.", "")
            }
        }
        val notice = model.notice
        if (link !is LinkState.Linked && notice != null) return told(notice)
        // A card lies there that ApduStudio can't use: said so, rather than asked to lay one.
        unusable(reader.card, link is LinkState.Linked)?.let { if (model.running == null) return it }
        // No card found yet, or found and not connected: how to lay it comes first, linked or not.
        val noCard = reader.card == CardState.None || reader.card is CardState.Looking || reader.card == CardState.Unreachable
        if (link !is LinkState.Linked && noCard) return placeMessage(model)
        if (link !is LinkState.Linked) {
            return Content.Message(
                "READY FOR A PC",
                "This phone is ready as a reader. Until you link it to ApduStudio on your PC, it shows only what the card said on arriving, and the phone’s own limits: it reads nothing stored on the card, and can’t pay with it or copy it.",
                when {
                    link is LinkState.None && link.lastPc != null -> "TO SEND THE CARD COMMANDS, LINK: THE KEY BELOW"
                    link is LinkState.None -> "TO SEND THE CARD COMMANDS, PAIR: THE KEY BELOW"
                    else -> ""
                },
            )
        }
        val running = model.running
        val fault = model.fault
        val shown = model.exchanges.lastOrNull()
        return when {
            running != null && now - running.sentAtMs >= HOLD_AFTER_MS -> Content.ExchangeView(hold(model, running, now))
            running != null -> Content.ExchangeView(runningPanel(model, running, now))
            // News while linked, not a failure: linked again after Android cut the network, said once.
            notice?.calm == true -> Content.Message(notice.title, notice.text, "THE NEXT COMMAND SHOWS HERE")
            fault != null && (shown == null || shown.sentAtMs < fault.atMs) -> Content.ExchangeView(lost(model, fault))
            reader.card !is CardState.InPlace && shown == null -> placeMessage(model)
            reader.card !is CardState.InPlace && reader.losses.count { now - it <= 60_000 } >= KEEPS_LOSING -> placeMessage(model)
            // The card gone, the last exchange stays, marked as from before.
            shown != null -> Content.ExchangeView(lastPanel(model, shown, gone = gone(reader.card, shown)))
            else -> Content.ExchangeView(readyPanel())
        }
    }

    /**
     * Whether the card [x] was sent to has gone: none in place, or one found again since, another
     * activation the PC hasn't reached yet and must reconnect to (phone-link.md §9.3).
     */
    private fun gone(card: CardState, x: Exchange): Boolean =
        card !is CardState.InPlace || (x.card != null && card.number != null && x.card != card.number)

    /** What the display says of a card that lies there and that ApduStudio can't use; null for any other. */
    private fun unusable(card: CardState, linked: Boolean): Content.Message? = when (card) {
        // Nothing is told of it: said once, by the foot when linked.
        is CardState.Unfit -> Content.Message(
            "CARD NOT PASSED ON",
            "This card said something the link can’t carry: ${card.why}. Try another card.",
            if (linked) "APDUSTUDIO SEES NO CARD" else "",
        )
        else -> null
    }

    /** The card lost this often in a minute: the display shows again how to lay it. */
    const val KEEPS_LOSING = 3

    /** How to lay the card when no mark can show over the antenna. */
    private const val UNMARKED = "Lay the card flat on the table, and the phone on it, screen up. Move the card slowly over the back of the phone until the CARD lamp lights."

    private fun placeMessage(model: ReaderModel): Content.Message {
        val antenna = model.phone.antenna as? Antenna.Declared
        // Never paired: what the card is for now, and what pairing adds, in that order.
        val first = model.link.let { it is LinkState.None && it.lastPc == null }
        val then = if (first) " To send the card commands, pair with ApduStudio on a PC first: the key below. ApduStudio is free for Windows, macOS and Linux, at ialto.github.io/apdustudio." else ""
        return if (antenna != null) {
            // How to lay the card must show under the mark; what pairing adds may scroll.
            val lay = "Lay the card flat on the table, then the phone on it, screen up, this mark over the card’s middle. The CARD lamp lights when the phone finds it."
            val top = "Lay the card flat on the table, then the top of the phone over the card’s middle, screen up. The CARD lamp lights when the phone finds it."
            Content.Message(
                "PLACE THE CARD",
                lay + then,
                "THE MARK IS WHERE THIS PHONE SAYS ITS ANTENNA IS",
                target = antenna,
                mustShow = lay.length,
                above = Content.Aside(top + then, "THIS PHONE SAYS ITS ANTENNA IS AT ITS TOP", mustShow = top.length),
                // No phone known yet has its antenna below the display: the words that need no mark.
                below = Content.Aside("$UNMARKED$then", "THIS PHONE SAYS ITS ANTENNA IS LOW ON ITS BACK"),
                unplaced = Content.Aside("$UNMARKED$then", "THE PHONE KEY BELOW SHOWS WHERE THE ANTENNA IS"),
            )
        } else {
            Content.Message(
                "PLACE THE CARD",
                "$UNMARKED$then",
                "THE PHONE DOESN’T SAY WHERE ITS ANTENNA IS",
            )
        }
    }

    /**
     * The three exchanges before the one shown, the latest first: before [shown], or the last
     * three when what is shown isn't in the list (a command running, a fault). By their order,
     * not their numbers: the commands of one call share ApduStudio's (§9.5).
     */
    private fun previous(model: ReaderModel, shown: Exchange? = null): List<PastRow> =
        model.exchanges.takeWhile { it !== shown }.takeLast(3).reversed().map { pastRow(it) }

    private fun pastRow(x: Exchange) = PastRow(
        name = x.name + if (x.reads) "" else " *",
        sw = x.sw?.let { sw(it) } ?: "—",
        time = time(x.ms).text,
        error = x.error,
        key = x.key,
        number = x.number,
        spoken = "Exchange ${x.number}, ${x.name}" + (if (x.reads) "" else ", not a reading command") +
            (x.sw?.let { ", status ${sw(it)}" } ?: ", ${x.meaning.lowercase()}") + ", ${time(x.ms).spoken}",
    )

    /** A held exchange in full; [x] is the review's open one. */
    private fun pastPanel(r: Review, x: Exchange): PastPanel {
        val i = r.open ?: 0
        val place = r.held.size - i
        return PastPanel(
            readout = time(x.ms).let { Readout("THE CARD TOOK", it.digits, it.unit, "The card took ${it.spoken}") },
            counter = counter(x.number),
            name = x.name,
            badge = badgeFor(x.reads, x.does),
            origin = x.origin,
            command = Hex.format(x.command),
            answer = Hex.format(x.response),
            sw = x.sw?.let { sw(it) } ?: "",
            meaning = x.meaning,
            error = x.error,
            sizes = "COMMAND ${count(x.command.size)} · ANSWER ${count(x.response.size)}" + if (x.sw != null) " + SW" else "",
            position = "$place OF ${r.held.size}",
            positionSpoken = "Exchange $place of ${r.held.size}, newest first",
            older = i > 0,
            newer = i < r.held.lastIndex,
        )
    }

    private fun badgeFor(reads: Boolean, does: String?) =
        if (reads) Badge("READS", BadgeStyle.OUTLINE) else Badge(does ?: "DOESN’T ONLY READ", BadgeStyle.FILLED)

    /** [gone]: the card that took it left since. */
    private fun lastPanel(model: ReaderModel, x: Exchange, gone: Boolean = false) = ExchangePanel(
        readout = time(x.ms).let {
            if (gone) {
                Readout("BEFORE THE CARD LEFT", it.digits, it.unit, "Last command, before the card left: ${it.spoken}")
            } else {
                Readout("LAST COMMAND", it.digits, it.unit, "Last command: ${it.spoken}")
            }
        },
        counter = counter(x.number),
        deadlineBar = null,
        name = x.name,
        badge = badgeFor(x.reads, x.does),
        origin = x.origin,
        command = bytes(x.command),
        answer = bytes(x.response),
        sw = x.sw?.let { sw(it) } ?: "",
        meaning = x.meaning,
        error = x.error,
        previous = previous(model, x),
        stale = gone,
    )

    private fun readyPanel() = ExchangePanel(
        readout = Readout("LAST COMMAND", "", "MS", "No command yet"),
        counter = counter(0),
        deadlineBar = null,
        name = "READY",
        badge = null,
        origin = "WAITING FOR APDUSTUDIO’S FIRST COMMAND",
        command = "",
        answer = "",
        sw = "",
        meaning = "",
        error = false,
        previous = emptyList(),
    )

    private fun runningPanel(model: ReaderModel, r: Running, now: Long): ExchangePanel {
        val elapsed = (now - r.sentAtMs).toDouble()
        return ExchangePanel(
            readout = time(elapsed).let { Readout("RUNNING", it.digits, it.unit, "Running: ${it.spoken}") },
            counter = counter(r.number),
            deadlineBar = null,
            name = r.name,
            badge = badgeFor(r.reads, r.does),
            origin = r.origin,
            command = bytes(r.command),
            answer = "…",
            sw = "",
            meaning = "WAITING FOR THE CARD",
            error = false,
            previous = previous(model),
        )
    }

    private fun hold(model: ReaderModel, r: Running, now: Long): ExchangePanel {
        val elapsed = now - r.sentAtMs
        val deadline = r.deadlineMs
        val asked = Apdu.expectedLength(r.command)
        val shown = time(elapsed.toDouble())
        return ExchangePanel(
            // The time ApduStudio gives the card for this command: its Phones dialog's, or a shorter one.
            readout = Readout(
                if (deadline != null) "RUNNING · ALLOWED ${Traffic.seconds(deadline.toLong())} S" else "RUNNING",
                shown.digits,
                shown.unit,
                "Running: ${shown.spoken}" + (deadline?.let { ", of ${Traffic.seconds(it.toLong())} seconds allowed" } ?: ""),
            ),
            counter = counter(r.number),
            deadlineBar = deadline?.let { (elapsed.toFloat() / it).coerceIn(0f, 1f) },
            name = r.name,
            badge = Badge("HOLD STILL", BadgeStyle.FILLED),
            origin = (asked?.let { "${count(it)} BYTES ASKED · " } ?: "") + r.origin,
            command = bytes(r.command),
            answer = "…",
            sw = "",
            meaning = "THE CARD IS WORKING: DON’T MOVE THE PHONE",
            error = false,
            previous = previous(model),
        )
    }

    /**
     * A command with no answer: the card left, or didn't answer in the time it had. The phone
     * then tells ApduStudio the card left, and looks for it again (§9.3).
     */
    private fun lost(model: ReaderModel, f: Fault): ExchangePanel {
        val timeout = f.timeoutMs
        return ExchangePanel(
            readout = Readout("NO ANSWER", "----", "", "No answer"),
            counter = counter(f.number),
            deadlineBar = null,
            name = if (timeout != null) "NO ANSWER IN TIME" else "CARD LOST",
            badge = Badge("FAULT", BadgeStyle.FAULT),
            // A fault has no sender: its line says the time the card had, or what happened to the command.
            originKey = if (timeout != null) "TIME IT HAD" else "WHAT HAPPENED",
            listedOrigin = timeout?.let { "${Traffic.seconds(it.toLong())} S" + if (f.shortened) Traffic.SHORTENED else "" },
            // Listed by name, a fault is one, and its command, when it has a name, has a line of its own.
            nameKey = "FAULT",
            commandName = f.name.takeIf { it.isNotBlank() },
            readoutListed = false,
            origin = when {
                timeout != null -> "IT HAD ${Traffic.seconds(timeout.toLong())} S" + if (f.shortened) Traffic.SHORTENED else ""
                // Only what the phone knows: when it found the card gone, which may have left before.
                // Found gone as the command began, as when nothing could go to it (§9.3), it says so.
                Traffic.seconds(f.afterMs) == "0.00" -> "THE PHONE LOST THE CARD AS THE COMMAND BEGAN"
                else -> "THE PHONE LOST THE CARD ${Traffic.seconds(f.afterMs)} S INTO THE COMMAND"
            },
            command = bytes(f.command),
            answer = "—",
            sw = "",
            meaning = when {
                // Shortened, the next command has its whole time again: nothing to set.
                timeout != null && !f.shortened -> MORE_TIME
                else -> "LOOKING FOR IT AGAIN; APDUSTUDIO KNOWS IT LEFT"
            },
            error = false,
            previous = previous(model),
        )
    }

    /**
     * Where a card gets more time for each command: ApduStudio's Phones dialog, in its words, or a
     * run's --timeout, which gives less when shorter; the phone can't tell which applied.
     */
    const val MORE_TIME = "MORE TIME? APDUSTUDIO › PHONES › TIME A CARD HAS FOR EACH COMMAND, OR THE RUN’S --TIMEOUT"

    /** Whether the last thing that happened is a command that ran out of time. */
    private fun timedOut(model: ReaderModel): Boolean {
        val fault = model.fault ?: return false
        return fault.timeoutMs != null && model.exchanges.none { it.sentAtMs >= fault.atMs }
    }

    /** How often the card was lost in the last minute, as CARD and the bay say it. */
    private fun lostIn(losses: Int) = when (losses) {
        0 -> "NOT IN THE LAST MINUTE"
        1 -> "1 TIME IN THE LAST MINUTE"
        else -> "$losses TIMES IN THE LAST MINUTE"
    }

    private fun cardRows(model: ReaderModel, losses: Int, now: Long): Content.Rows {
        val card = model.reader.card
        val lost = KeyValue("LOST", lostIn(losses))
        val rows = when (card) {
            is CardState.InPlace -> {
                val info = card.info
                listOf(KeyValue("TECHNOLOGY", technology(info.facts))) + identifiers(info.facts) + offered(info.facts) + memory(info) + listOfNotNull(
                    KeyValue("ATR", grouped(info.atr)),
                    info.facts.historical?.let { KeyValue("HISTORICAL", historical(it)) },
                    KeyValue("IN PLACE FOR", clock(now - card.sinceMs)),
                    lost,
                )
            }
            is CardState.Unfit ->
                listOf(KeyValue("CARD", "NOT PASSED ON"), KeyValue("TECHNOLOGY", card.facts.tech.label)) + identifiers(card.facts) + offered(card.facts) + lost
            is CardState.Looking -> listOf(KeyValue("CARD", "LOOKING FOR IT"), lost)
            CardState.Unreachable -> listOf(KeyValue("CARD", "FOUND, NOT CONNECTED"), lost)
            CardState.None -> listOf(KeyValue("CARD", "NONE"), lost)
        }
        val note = when {
            card is CardState.Unfit -> "This card said something the link can’t carry: ${card.why}. This phone tells no PC of it."
            model.link !is LinkState.Linked -> null
            card is CardState.InPlace && card.info.facts.served.storage -> STORAGE_NOTE
            else -> "The ATR is built by this app from what the card said, as a contactless PC/SC reader builds it."
        }
        val facts = when (card) {
            is CardState.InPlace -> card.info.facts
            is CardState.Unfit -> card.facts
            else -> null
        }
        return Content.Rows("THE CARD", rows = rows, note = listOfNotNull(note, facts?.let(::offeredNote)).joinToString(" ").ifEmpty { null })
    }

    /** A storage card's APDUs are the phone's to carry out, as a PC/SC reader's firmware does (§8.5). */
    private const val STORAGE_NOTE = "This card takes no APDUs of its own: scripts reach its memory with PC/SC’s class FF commands, " +
        "which this app carries out as a contactless PC/SC reader does. Its ATR is built so too."

    /** The card's technology, and how the phone reaches it: its APDUs, or a storage card's commands (§8.2). */
    private fun technology(facts: CardFacts) = "${facts.tech.label} · ${if (facts.served.storage) "STORAGE CARD" else "ISO-DEP"}"

    /**
     * What the phone reaches of a storage card's memory, by the class that serves it, and the
     * longest frame that class sends; nothing for an ISO-DEP card.
     */
    private fun memory(info: CardInfo): List<KeyValue> {
        val facts = info.facts
        val memory = when (facts.served) {
            Served.ISO_DEP -> return emptyList()
            // Android's count of the blocks is a guess, which bounds nothing (§8.5): not shown as the card's.
            Served.MIFARE_CLASSIC -> "BLOCKS OF 16 BYTES · SECTOR KEYS"
            Served.MIFARE_ULTRALIGHT -> "PAGES OF 4 BYTES"
            Served.NFC_V -> "BLOCKS, AS THE CARD SETS THEM"
            Served.NFC_A, Served.NFC_B, Served.NFC_F -> "FRAMES ONLY, NO MEMORY COMMANDS"
        }
        return listOfNotNull(
            KeyValue("MEMORY", memory),
            info.frames?.let { KeyValue("LONGEST FRAME", "${count(it.maxFrame)} BYTES") },
        )
    }

    /**
     * The classes Android offers for the card's memory on this phone (`storage_classes`, §6.1),
     * named as Android names them: what Android makes of the card's answer, not what a standard
     * says of it.
     */
    private fun offered(facts: CardFacts): List<KeyValue> =
        if (facts.storage.isEmpty()) emptyList() else listOf(KeyValue("ANDROID OFFERS", classes(facts).joinToString(" · ") { it.uppercase(Locale.ROOT).replace(' ', '\u00A0') }))

    /** A class missing says nothing of the card, only of the phone (§6.1). */
    private fun offeredNote(facts: CardFacts): String? = classes(facts).takeIf { it.isNotEmpty() }?.let {
        "Android on this phone offers ${it.joinToString(" and ")} for this card; another phone may not, whatever the card."
    }

    private fun classes(facts: CardFacts) = StorageClass.entries.filter { it in facts.storage }.map {
        when (it) {
            StorageClass.MIFARE_CLASSIC -> "MIFARE Classic"
            StorageClass.MIFARE_ULTRALIGHT -> "MIFARE Ultralight"
        }
    }

    /** A card's identifier and what its technology adds, under the names their standards give them. */
    private fun identifiers(facts: CardFacts): List<KeyValue> {
        fun row(name: String, bytes: ByteArray?) = bytes?.let { KeyValue(name, grouped(it)) }
        return listOfNotNull(
            KeyValue(facts.uidName, grouped(facts.uid)),
            row("ATQA", facts.atqa),
            row("SAK", facts.sak),
            row("APPLICATION DATA", facts.applicationData),
            row("PROTOCOL INFO", facts.protocolInfo),
            row("PMM", facts.pmm),
            row("SYSTEM CODE", facts.systemCode),
            row("DSFID", facts.dsfid),
            row("RESPONSE FLAGS", facts.responseFlags),
        )
    }

    /**
     * Until when the screen stays on (§11.2: reader mode stops with it), linked: while a command
     * runs ([Long.MAX_VALUE]); else after the link began, a command ended or the card came or was
     * lost, whichever is last, [SCREEN_WITH_CARD_MS] with a card in place, which the PC may hold,
     * and [SCREEN_ON_MS] without, so that the phone locks in the end. Null unlinked: as Android
     * sets it.
     */
    fun screenOnUntil(model: ReaderModel): Long? {
        val link = model.link as? LinkState.Linked ?: return null
        if (model.running != null) return Long.MAX_VALUE
        val card = model.reader.card
        val last = listOfNotNull(
            link.sinceMs,
            model.exchanges.lastOrNull()?.answeredAtMs,
            model.fault?.atMs,
            model.reader.losses.lastOrNull(),
            (card as? CardState.Looking)?.lostAtMs,
            (card as? CardState.InPlace)?.sinceMs,
        ).maxOrNull() ?: return Long.MAX_VALUE
        return last + if (card is CardState.InPlace) SCREEN_WITH_CARD_MS else SCREEN_ON_MS
    }

    /** How long the screen stays on, linked with no card, after the last command, loss or link. */
    const val SCREEN_ON_MS = 600_000L

    /** How long it stays on with a card in place, after the last command, card change or link. */
    const val SCREEN_WITH_CARD_MS = 3_600_000L

    private fun phoneRows(model: ReaderModel, screenOn: Boolean): Content.Rows {
        val phone = model.phone
        val limits = model.reader.limits
        val withCard = if (model.reader.power == NfcPower.ABSENT) "NO NFC ON THIS PHONE" else "SHOWN WITH A CARD"
        val linked = model.link is LinkState.Linked
        return Content.Rows(
            "THIS PHONE, AS ANDROID REPORTS IT",
            rows = listOf(
                KeyValue("PHONE", "${phone.model.uppercase()} · ANDROID ${phone.androidRelease}"),
                KeyValue("NFC STACK", phone.stack?.let { "${it.maker} (${it.source})" } ?: "NOT GIVEN BY ANDROID"),
                KeyValue("NFC FIRMWARE", "NOT GIVEN BY ANDROID"),
                KeyValue("LONGEST COMMAND", limits?.let { "${count(it.maxTransceiveLength)} BYTES" } ?: withCard),
                KeyValue("EXTENDED APDUS", limits?.let { if (it.extendedApdus) "YES" else "NO" } ?: withCard),
                KeyValue("ANDROID’S DEFAULT TIME", limits?.let { "${it.defaultTimeoutMs} MS" } ?: withCard),
                KeyValue("WI-FI LOW LATENCY", lowLatency(model.lowLatency)),
                KeyValue("LINK", if (linked) "TLS 1.3 · PINNED" else "NONE"),
                KeyValue("SCREEN", if (screenOn) "KEPT ON" else "AS ANDROID SETS IT"),
            ),
            antenna = phone.antenna,
            note = "Each command has the time ApduStudio gives it (“Time a card has for each command”, in its Phones dialog), not Android’s default.\n\n" +
                "Linked, with a card on it, the phone doesn’t lock: the screen stays on so that reader mode keeps the card " +
                "for the PC, up to an hour with no command, link or card change. With no card, 10 minutes. Then the phone " +
                "locks as Android sets it, which on recent Android versions ends the link. Linked and on the screen, the app asks Android " +
                "for Wi-Fi’s low latency, which Android gives on a Wi-Fi network only, and only if this phone’s Wi-Fi can: " +
                "it doesn’t say which.",
        )
    }

    /** What the PHONE view says of Wi-Fi's low latency: what was asked, and Android's answer. */
    private fun lowLatency(state: LowLatency): String = when (state) {
        LowLatency.OFF -> "OFF"
        LowLatency.ASKED -> "ASKED OF ANDROID"
        LowLatency.REFUSED -> "REFUSED BY ANDROID"
        LowLatency.NOT_GIVEN -> "NOT GIVEN BY ANDROID"
    }

    /** LOG: the exchanges held when it opened, newest first, which don't move while read. */
    private fun held(model: ReaderModel, r: Review): Content.Log {
        val n = r.held.size
        return Content.Log(
            title = when (n) {
                0 -> "NO EXCHANGE YET"
                1 -> "1 EXCHANGE"
                else -> "${count(n)} EXCHANGES, NEWEST FIRST"
            },
            rows = r.held.reversed().map { pastRow(it) },
            focus = r.last?.let { r.held.lastIndex - it },
            note = when {
                model.link !is LinkState.Linked -> "No PC linked: no exchanges. Nothing is sent to the card."
                n == 0 -> "None when LOG opened. LOG again brings in the new ones."
                else -> "Touch one to read all of it. The list holds still while you read: LOG again brings in the new ones, " +
                    "LIVE goes back to live. * Doesn’t only read: an agent’s waits for your approval in ApduStudio’s window. The full log stays on the PC."
            },
        )
    }

    /** What a paired PC can do, where the person pairs, and in HELP. */
    const val PAIR_ONLY = "Pair only with a PC you control. While linked, it can send any command to the card you lay on this phone."

    /** Why the app asks for the local network, as it asks (phone-link.md §3.1). */
    const val LOCAL_NETWORK_WHY = "To reach the PC whose code you scanned, ApduStudio for Android needs your local network. It connects to that PC only."

    private fun told(notice: Notice) = Content.Message(
        notice.title,
        notice.text,
        if (notice.settings) "ALLOW IT IN ANDROID’S SETTINGS: THE KEY BELOW OPENS THEM" else "",
        alarm = true,
    )

    /** The pairing: the value to compare once a code is scanned, else what went wrong, else the PCs kept. */
    private fun pcs(link: LinkState.Pairing, notice: Notice?, phone: String): Content {
        link.forgetting?.let { pc ->
            return Content.Message(
                "FORGET ${pc.name.uppercase()}?",
                "This phone forgets ${pc.name}${pc.key?.let { " (fingerprint ${it.replace(' ', '\u00A0')})" } ?: ""}, and links to it again only after a new pairing. ApduStudio keeps this phone in its Phones dialog until you forget it there too.",
                "TO KEEP IT, GO BACK",
            )
        }
        val comparison = link.comparison
        if (comparison != null) {
            return Content.Rows(
                "COMPARE WITH APDUSTUDIO’S WINDOW",
                fingerprint = comparison,
                rows = listOf(
                    KeyValue(
                        "NOW",
                        when (link.stage) {
                            PairStage.LOCAL_NETWORK -> "ASKING FOR THE LOCAL NETWORK"
                            PairStage.CONNECTING -> "CONNECTING TO THE PC"
                            PairStage.WAITING, null -> "WAITING FOR THE PC’S ANSWER"
                        },
                    ),
                ),
                note = "$PAIR_ONLY\n\n" + if (link.stage == PairStage.LOCAL_NETWORK) {
                    LOCAL_NETWORK_WHY
                } else {
                    // The name the window gives this phone: its model, as the phone sends it (phone-link.md §4.2).
                    "ApduStudio’s window shows a value when this phone${if (phone.isBlank()) "" else ", “$phone”,"} asks to pair. " +
                        "Choose “Pair” there only if it is this one, all four groups, and “No” otherwise."
                },
            )
        }
        if (notice != null) return told(notice)
        val rows = link.pcs.map {
            KeyValue(
                it.name.uppercase(),
                it.linkedDaysAgo?.let { d -> "LAST LINKED ${daysAgo(d)}" } ?: "NOT LINKED YET",
                forget = it.id,
                detail = it.key?.let { k -> "FINGERPRINT $k" },
            )
        }
        return Content.Rows(
            "PCS THIS PHONE PAIRED WITH",
            rows = rows.ifEmpty { listOf(KeyValue("NONE YET", "")) },
            note = (link.linking?.let { "This phone goes on linking to $it while this list shows. Scanning a code stops that.\n\n" } ?: "") +
                "$PAIR_ONLY\n\n" + "Scan the pairing code in ApduStudio’s Phones dialog: this phone then shows a value to compare with its window." +
                if (rows.isEmpty()) "" else " Touch a PC to forget it.",
        )
    }

    private fun helpRows() = Content.Rows(
        "PAIR A PC",
        rows = listOf(
            KeyValue("1", "OPEN PHONES IN APDUSTUDIO"),
            KeyValue("2", "CHOOSE PAIR A PHONE"),
            KeyValue("3", "SCAN THE PAIRING CODE IT SHOWS"),
            KeyValue("4", "SAME VALUE? CHOOSE PAIR ON THE PC"),
        ),
        numbered = true,
        note = "No ApduStudio yet? It is free for Windows, macOS and Linux, at ialto.github.io/apdustudio.\n\n$PAIR_ONLY The camera is asked for only when you scan.",
    )

    private fun bay(model: ReaderModel, losses: Int): Bay {
        val reader = model.reader
        val linked = model.link is LinkState.Linked
        when {
            reader.power == NfcPower.OFF -> return Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "WHILE NFC IS OFF", "")
            reader.power == NfcPower.ABSENT -> return Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "THIS PHONE HAS NO NFC", "")
            reader.notAnswering -> return Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "WHILE NFC ISN’T ANSWERING", "")
        }
        return when (val card = reader.card) {
            is CardState.InPlace -> Bay(
                BayLook.IN_PLACE,
                "CARD IN PLACE",
                "${card.info.facts.tech.label} · ${if (card.info.facts.served.storage) "STORAGE" else "ISO-DEP"} · ${Hex.format(card.info.facts.uid)}",
                "ATR ${Hex.format(card.info.atr)}",
            )
            is CardState.Looking -> Bay(
                BayLook.SEARCHING,
                "LOOKING FOR THE CARD",
                if (losses == 0) "NOT LOST IN THE LAST MINUTE" else "LOST ${lostIn(losses)}",
                // After a time out the card wasn't misplaced: no advice on laying it.
                if (timedOut(model)) "" else "KEEP IT FLAT UNDER THE PHONE",
            )
            is CardState.Unfit ->
                Bay(BayLook.EMPTY, "CARD NOT PASSED ON", "${card.facts.tech.label} · ${Hex.format(card.facts.uid)}", "THE LINK CAN’T CARRY ITS DATA")
            CardState.Unreachable -> Bay(BayLook.EMPTY, "CARD NOT REACHED", "FOUND, BUT IT DIDN’T CONNECT", "TAKE IT AWAY AND LAY IT BACK")
            CardState.None -> if (linked) {
                Bay(BayLook.SEARCHING, "NO CARD YET", "LOOKING FOR IT…", "APDUSTUDIO SEES IT WHEN IT COMES")
            } else {
                Bay(BayLook.EMPTY, "NO CARD", "LAY ONE UNDER THE PHONE", "CARD LAMP LIGHTS ON FINDING ONE")
            }
        }
    }

    private fun mainKey(model: ReaderModel): MainKey {
        val link = model.link
        val reader = model.reader
        val forgetting = (link as? LinkState.Pairing)?.forgetting
        return when {
            link is LinkState.Linked -> MainKey("STOP", "CLOSES THE LINK AT ONCE", MainStyle.STOP, MainAction.STOP,
                "Stop: closes the link with ${link.pc} at once")
            link is LinkState.Linking -> MainKey("STOP", "TRYING ${link.pc.uppercase()}", MainStyle.PLAIN, MainAction.STOP, "Stop trying to link to ${link.pc}")
            forgetting != null -> MainKey("FORGET", "${forgetting.name.uppercase()}, ON THIS PHONE", MainStyle.STOP, MainAction.FORGET,
                "Forget ${forgetting.name}")
            link is LinkState.Pairing && link.stage != null -> MainKey("STOP", "PAIRING", MainStyle.PLAIN, MainAction.STOP, "Stop pairing")
            model.notice?.settings == true -> MainKey("ALLOW", "IN ANDROID’S SETTINGS", MainStyle.PLAIN, MainAction.APP_SETTINGS,
                "Allow it in Android’s settings")
            reader.power == NfcPower.ABSENT -> MainKey("NO NFC", "THIS PHONE CAN’T BE A READER", MainStyle.PLAIN, MainAction.NONE,
                "No NFC: this phone can’t be a reader")
            link is LinkState.Pairing -> MainKey("SCAN", "THE PAIRING CODE ON THE PC", MainStyle.SCAN, MainAction.SCAN,
                "Scan the pairing code")
            reader.power == NfcPower.OFF || reader.notAnswering -> MainKey("NFC", "OPENS THE NFC SETTINGS", MainStyle.PLAIN,
                MainAction.NFC_SETTINGS, "Open the NFC settings")
            link is LinkState.None && link.lastPc != null -> MainKey("LINK", "TO ${link.lastPc.uppercase()}, LAST ${if (link.lastLinked) "LINKED" else "PAIRED"}",
                MainStyle.PLAIN, MainAction.LINK, "Link to ${link.lastPc}")
            else -> MainKey("PAIR", "WITH APDUSTUDIO ON A PC", MainStyle.PLAIN, MainAction.PAIR, "Pair with ApduStudio on a PC")
        }
    }

    // Formatting, as the display writes figures.

    /** A command's time in milliseconds: one decimal under 100 ms. */
    fun ms(v: Double): String = if (v < 100) String.format(Locale.ROOT, "%.1f", v) else v.roundToLong().toString()

    /** A time as the display writes it, [digits] then [unit]; [spoken], as TalkBack reads it. */
    data class Time(val digits: String, val unit: String, val spoken: String) {
        val text: String get() = "$digits $unit"
    }

    /**
     * A command's time: in milliseconds under a second, in seconds from there, so that one command
     * keeps one unit as it runs and ends; four digits at most, the readout's.
     */
    fun time(v: Double): Time = when {
        v < 999.5 -> Time(ms(v), "MS", "${ms(v)} milliseconds")
        v < 99_995 -> Traffic.seconds(v.roundToLong()).let { Time(it, "S", "$it seconds") }
        v < 999_950 -> String.format(Locale.ROOT, "%.1f", v / 1000).let { Time(it, "S", "$it seconds") }
        else -> (v / 1000).roundToLong().toString().let { Time(it, "S", "$it seconds") }
    }

    /**
     * [text] whole if it [fits]; else, when it ends in bytes, as many of its first bytes as fit
     * with an ellipsis and its last two: whole bytes only. Else [text], for the line to cut.
     */
    fun fitBytes(text: String, fits: (String) -> Boolean): String {
        if (fits(text)) return text
        val words = text.split(' ')
        val start = words.indices.reversed().takeWhile { words[it].matches(BYTE) }.lastOrNull() ?: return text
        val head = words.subList(0, start)
        val bytes = words.subList(start, words.size)
        if (bytes.size < 4) return text
        val tail = bytes.takeLast(2)
        for (k in bytes.size - 3 downTo 1) {
            val candidate = (head + bytes.take(k) + "…" + tail).joinToString(" ")
            if (fits(candidate)) return candidate
        }
        return (head + "…" + tail).joinToString(" ")
    }

    private val BYTE = Regex("[0-9A-F]{2}")

    fun counter(n: Int): String = n.toString().padStart(3, '0')

    /** Thousands set apart by a space that doesn't break: 65 279. */
    fun count(n: Int): String = n.toString().reversed().chunked(3).joinToString("\u00A0").reversed()

    fun sw(value: Int): String = Hex.format(byteArrayOf((value shr 8).toByte(), value.toByte()))

    /** The bytes, all of them up to [SHOWN_BYTES]; past that, the first ones and the count. */
    fun bytes(data: ByteArray): String =
        if (data.size <= SHOWN_BYTES) {
            Hex.format(data)
        } else {
            Hex.format(data, 0, SHOWN_BYTES - 8) + " … ${count(data.size)} BYTES"
        }

    /** How long ago, as the status line writes it: by the second under a minute, then by the minute. */
    fun ago(ms: Long): String {
        val s = (ms / 1000).coerceAtLeast(0)
        return when {
            s < 60 -> "$s S AGO"
            s < 3_600 -> "${s / 60} MIN AGO"
            else -> "${s / 3_600} H ${(s % 3_600 / 60).toString().padStart(2, '0')} MIN AGO"
        }
    }

    private fun agoSpoken(ms: Long): String {
        val s = (ms / 1000).coerceAtLeast(0)
        return when {
            s < 60 -> "$s seconds ago"
            s < 3_600 -> "${s / 60} minutes ago"
            else -> "${s / 3_600} hours ${s % 3_600 / 60} minutes ago"
        }
    }

    /** When [ago] of [age] changes next: at the next second under a minute, then at the next minute. */
    private fun agoChanges(age: Long, now: Long): Long =
        if (age < 60_000) now + 1_000 - age.coerceAtLeast(0) % 1_000 else now + 60_000 - age % 60_000

    private fun clock(ms: Long): String {
        val s = (ms / 1000).coerceAtLeast(0)
        return String.format(Locale.ROOT, "%02d:%02d", s / 60, s % 60)
    }

    /** Historical bytes, and their characters when all are printable. */
    private fun historical(bytes: ByteArray): String {
        val text = bytes.map { it.toInt() and 0xFF }
        val printable = text.isNotEmpty() && text.all { it in 0x20..0x7E }
        // The text on a line of its own, under the bytes it reads.
        return grouped(bytes) + if (printable) "\n\"" + text.joinToString("") { it.toChar().toString() } + "\"" else ""
    }

    /**
     * Bytes for a row of CARD, in groups of four that a line doesn't split, so that a long value
     * breaks between groups and leaves no byte alone: a last byte joins the group before it.
     */
    fun grouped(bytes: ByteArray): String {
        val hex = Hex.format(bytes).split(' ').filter { it.isNotEmpty() }
        val groups = hex.chunked(4).toMutableList()
        if (groups.size > 1 && groups.last().size == 1) groups[groups.size - 2] = groups[groups.size - 2] + groups.removeAt(groups.size - 1)
        return groups.joinToString(" ") { it.joinToString("\u00A0") }
    }

    private fun daysAgo(days: Int): String = when (days) {
        0 -> "TODAY"
        1 -> "YESTERDAY"
        else -> "$days\u00A0DAYS\u00A0AGO"
    }
}

/** A command's structure, as ISO/IEC 7816-4 lays it out: nothing of its meaning. */
object Apdu {
    /**
     * How many bytes the command asks for (its Le), or null when it asks none or its length
     * doesn't fit a case of ISO/IEC 7816-4.
     */
    fun expectedLength(c: ByteArray): Int? {
        if (c.size < 5) return null
        val b4 = c[4].toInt() and 0xFF
        fun u16(i: Int) = ((c[i].toInt() and 0xFF) shl 8) or (c[i + 1].toInt() and 0xFF)
        return when {
            c.size == 5 -> if (b4 == 0) 256 else b4
            b4 != 0 && c.size == 5 + b4 -> null
            b4 != 0 && c.size == 6 + b4 -> (c.last().toInt() and 0xFF).let { if (it == 0) 256 else it }
            b4 == 0 && c.size == 7 -> u16(5).let { if (it == 0) 65536 else it }
            b4 == 0 && c.size > 7 -> {
                val lc = u16(5)
                when (c.size) {
                    7 + lc -> null
                    9 + lc -> u16(7 + lc).let { if (it == 0) 65536 else it }
                    else -> null
                }
            }
            else -> null
        }
    }
}
