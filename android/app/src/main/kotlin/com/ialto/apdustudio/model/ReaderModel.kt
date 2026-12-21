// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.LowLatency
import com.ialto.apdustudio.nfc.PhoneInfo
import com.ialto.apdustudio.nfc.ReaderStatus
import kotlinx.coroutines.flow.StateFlow

/** A PC this phone was paired with; [id] names it to forget it. */
/** [linkedDaysAgo]: when it last linked, in days; null if it never did. [key]: its fingerprint, in groups. */
data class PairedPc(val name: String, val linkedDaysAgo: Int?, val id: String = name, val key: String? = null)

/** Where a pairing stands, once a code was scanned. */
enum class PairStage {
    /** Android asks the person for the local network. */
    LOCAL_NETWORK,
    CONNECTING,

    /** ApduStudio asks the person at the PC. */
    WAITING,
}

/** What the phone told the person last, until they act again; [settings]: the app's settings grant what is missing. */
/** What the phone tells; [calm]: news shown while linked, not a failure. */
data class Notice(val title: String, val text: String, val settings: Boolean = false, val calm: Boolean = false)

/** The link to ApduStudio on a PC. */
sealed interface LinkState {
    /**
     * No PC linked. [lastPc]: the one the main key links to, if a PC was paired: the one linked
     * last, or paired since, then [lastLinked] is false if it never linked.
     */
    data class None(val lastPc: String? = null, val lastLinked: Boolean = true) : LinkState

    /**
     * Connecting to [pc], paired before; [note]: what ended the last link, when the person should
     * know (§10.3), and [cause], it in short, the display's title; [listen]: the PC may need to
     * listen for the paired phones again.
     */
    data class Linking(val pc: String, val note: String? = null, val cause: String? = null, val listen: Boolean = false) : LinkState

    /**
     * Linked to [pc] over [transport] ("WI-FI"); [rttMs], the link's last round trip, once
     * measured; [sinceMs], when the link began, on the clock of [ReaderFeed.now].
     */
    data class Linked(val pc: String, val transport: String, val rttMs: Int?, val sinceMs: Long? = null) : LinkState

    /**
     * Pairing a PC: the PCs paired before, the last one first; once a code was scanned, the value
     * to compare with ApduStudio's window, in groups, and where the pairing stands; [forgetting],
     * a PC the person chose to forget, until they confirm; [linking], the PC the phone goes on
     * linking to while the list shows, until a code is scanned.
     */
    data class Pairing(
        val pcs: List<PairedPc>,
        val comparison: List<String>? = null,
        val stage: PairStage? = null,
        val forgetting: PairedPc? = null,
        val linking: String? = null,
    ) : LinkState
}

/**
 * A command to the card and its answer, with ApduStudio's words for them: the app decodes
 * nothing, and shows the bytes always.
 */
class Exchange(
    /** The exchange's number in this link. */
    val number: Int,
    /** ApduStudio's name for the command: "SELECT". */
    val name: String,
    /** Whether ApduStudio counts it as a reading command. */
    val reads: Boolean,
    /** For a command that doesn't only read, ApduStudio's words for what it does: "VERIFIES A PIN". */
    val does: String?,
    /** Who sent it: "SCRIPT", "AGENT · APPROVED IN THE WINDOW". */
    val origin: String,
    val command: ByteArray,
    /** The answer's data, without its status word. */
    val response: ByteArray,
    /** The status word, when the card gave one. */
    val sw: Int?,
    /** ApduStudio's meaning of the status word: "SUCCESS". */
    val meaning: String,
    /** The command ended in an error: no answer, or a status word ISO/IEC 7816-4 counts as one. */
    val error: Boolean,
    /** How long the card took, as the phone measured it. */
    val nanos: Long,
    /** When it was sent, on the clock of [ReaderFeed.now]. */
    val sentAtMs: Long,
    /** Which exchange: its link, and its request's id in that link. */
    val key: ExchangeKey,
    /** The card's activation the command was sent to (phone-link.md §9.3), when known. */
    val card: Long? = null,
) {
    val ms: Double get() = nanos / 1_000_000.0
    val answeredAtMs: Long get() = sentAtMs + nanos / 1_000_000
}

/**
 * Which exchange, across the automatic links to one PC, which keep the exchanges (phone-link.md
 * §11.2): the link's number on this phone, and the request's id in that link (§9.1), which
 * starts again at 1 with each link.
 */
data class ExchangeKey(val link: Int, val id: Long) : Comparable<ExchangeKey> {
    override fun compareTo(other: ExchangeKey) = compareValuesBy(this, other, { it.link }, { it.id })
}

/** A command sent to the card and not answered yet. */
class Running(
    val number: Int,
    val name: String,
    val reads: Boolean,
    val does: String?,
    val origin: String,
    val command: ByteArray,
    val sentAtMs: Long,
    /** ApduStudio's deadline for this command, when it gave one. */
    val deadlineMs: Int?,
)

/** A command that ended without an answer. */
class Fault(
    val number: Int,
    /** The command's own name (§9.5), empty when it has none. */
    val name: String,
    val command: ByteArray,
    /** The time out reached, or null when the card left before it. */
    val timeoutMs: Int?,
    val afterMs: Long,
    val atMs: Long,
    /** Whether the phone shortened that time out after a failed command (§9.3). */
    val shortened: Boolean = false,
)

/** Everything the faceplate shows. */
data class ReaderModel(
    val reader: ReaderStatus,
    val phone: PhoneInfo,
    val link: LinkState = LinkState.None(),
    /** The exchanges of the link, the latest last. */
    val exchanges: List<Exchange> = emptyList(),
    val running: Running? = null,
    val fault: Fault? = null,
    val notice: Notice? = null,
    /** Wi-Fi's low latency, as the app asked it of Android. */
    val lowLatency: LowLatency = LowLatency.OFF,
)

/**
 * Where the faceplate's data comes from. The NFC side gives the card and the phone; the link to
 * ApduStudio, later, gives the rest. The keys call the actions: none of them sends anything to
 * the card.
 */
interface ReaderFeed {
    val model: StateFlow<ReaderModel>

    /** The clock of the model's times, in milliseconds. */
    fun now(): Long

    /** STOP: closes the link at once. */
    fun stop()

    /** LINK: links to the last PC paired. */
    fun link()

    /** PAIR: shows the paired PCs, and the scan key. */
    fun pair()

    /** SCAN, where no camera reads the code: the demo moves on. */
    fun scan()

    /** Back, while pairing: forgetting is called off, or pairing ends; [all] (LIVE): both. */
    fun leavePairing(all: Boolean = false)

    /** The camera read [text]. */
    fun scanned(text: String) = Unit

    /** The camera wasn't granted ([refused]), or didn't open: the display says what to do. */
    fun noCamera(refused: Boolean = true) = Unit

    /** A PC's row was touched while pairing: the display asks to confirm. */
    fun askForget(id: String) = Unit

    /** FORGET: the PC chosen is forgotten. */
    fun forget() = Unit

    /** APP SETTINGS: the person went to grant what was missing. */
    fun resumed() = Unit
}
