// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Outcome
import java.io.ByteArrayOutputStream

/**
 * How a storage card's command reaches the class that serves it: each call through the engine,
 * which keeps the command's NFC timeout and the phone's deadline over all its calls, and reads
 * Android's exceptions (phone-link.md §9.3).
 */
interface StorageReach {
    /**
     * Runs [work] on the card's class, with the class's time limit it must have in force:
     * its result, or null when the call failed with the card still there, after which the
     * command goes on (§8.5). [timerUs]: a transparent exchange's timer, which may raise that
     * limit (§8.7). Throws [StorageEnded] when the command can't go on.
     */
    suspend fun <T> call(timerUs: Long? = null, work: suspend StoragePort.(limitMs: Int?) -> T): T?
}

/**
 * A storage card's command ended without an answer of the phone's: the card left, the phone
 * closed it, the NFC service... [cycle]: reader mode goes off and on once after the `card`
 * `out`, as after a time out, for a card that seemed gone after a silence (§9.3).
 */
class StorageEnded(val outcome: Outcome, val cycle: Boolean = false) : Exception(outcome.word)

/**
 * The command's NFC timeout passed between two of its calls: the phone makes no other, and
 * answers `6F 00`, with no data; the card is still there (§9.3).
 */
class StorageOutOfTime : Exception("the NFC timeout passed between two calls")

/**
 * The keys LOAD KEYS put in the phone's memory (§8.5): 16 numbers, for the link only. They are
 * never written to the phone's storage or its log, and never shown by [toString].
 */
class Keys {
    private val keys = arrayOfNulls<ByteArray>(COUNT)

    fun load(number: Int, key: ByteArray) {
        keys[number] = key.copyOf()
    }

    /** The key under [number], or null when none is loaded (or the number is above 15). */
    operator fun get(number: Int): ByteArray? = keys.getOrNull(number)

    /** The link ended: the keys go, wiped first. */
    fun clear() {
        for (key in keys) key?.fill(0)
        keys.fill(null)
    }

    override fun toString() = "Keys"

    companion object {
        const val COUNT = 16
    }
}

/**
 * The phone as a PC/SC reader's firmware for a storage card (phone-link.md §8.5 to §8.7): it
 * answers every command itself, by part 3 and its supplement for contactless cards, calling
 * the class that serves the card when a command needs it, and only what that class has. Where
 * the standards are silent, the choices are the specification's. One for each activation: what
 * it remembers of the card (the sector authenticated, the size of an NFC-V card's blocks) ends
 * with it. [keys]: the link's.
 */
class StorageCard(private val facts: CardFacts, private val maxFrame: Int, private val keys: Keys) {
    /** The sector of a MIFARE Classic card authenticated last, while no call failed since. */
    private var sector: Int? = null

    /** The size of an NFC-V card's blocks, from the last block read. */
    private var blockSize: Int? = null

    /** A transparent session is open: MANAGE SESSION started it, and nothing ended it (§8.7). */
    private var session = false

    /** The last command sent a transparent exchange's frame to the card. */
    private var exchanged = false

    /**
     * How long after the last command the phone leaves out its own check that the card is there,
     * which may disturb what a script has under way (§8.2): 30 s while a sector is authenticated
     * or a session is open, 3 s after a transparent exchange outside one, whose frames often go in
     * pairs; 0 otherwise.
     */
    val quietMs: Long
        get() = when {
            sector != null || session -> HELD_QUIET_MS
            exchanged -> EXCHANGE_QUIET_MS
            else -> 0
        }

    /** The phone's own check that the card is there ran: it may start the card anew, and the sector authenticated goes (§8.5). */
    fun presenceChecked() {
        sector = null
    }

    /** The link ended, or another began: the sector authenticated and the session go, with the keys (§8.5, §8.7). */
    fun linkEnded() {
        sector = null
        session = false
        exchanged = false
    }

    /**
     * The phone's answer to [apdu], its status word last. Its checks, in this order: a class
     * other than `FF`, `68 00`; an instruction its class doesn't carry out, `6A 81`; then the
     * command's form, its P1-P2 and its data, as each command has them.
     */
    suspend fun answer(apdu: ByteArray, reach: StorageReach): ByteArray {
        exchanged = false
        if (!Pcsc.isClassFf(apdu)) return sw(0x6800)
        val served = facts.served
        return when (apdu[1].u()) {
            0xCA -> Pcsc.getData(apdu, facts)
            0xB0 -> when (served) {
                Served.MIFARE_ULTRALIGHT -> readPages(apdu, reach)
                Served.MIFARE_CLASSIC -> readBlock(apdu, reach)
                Served.NFC_V -> readBlocks(apdu, reach)
                else -> sw(0x6A81)
            }
            0xD6 -> when (served) {
                Served.MIFARE_ULTRALIGHT -> writePage(apdu, reach)
                Served.MIFARE_CLASSIC -> writeBlock(apdu, reach)
                Served.NFC_V -> writeBlockV(apdu, reach)
                else -> sw(0x6A81)
            }
            0x82 -> loadKey(apdu)
            0x86 -> if (served == Served.MIFARE_CLASSIC) authenticate(apdu, reach) else sw(0x6A81)
            0xC2 -> envelope(apdu, reach)
            else -> sw(0x6A81)
        }
    }

    // READ BINARY (part 3, §3.2.2.1.8): P1-P2 is a page or a block, not a byte's address.

    /** What a READ BINARY asks: [want] bytes; [leZero], Le `00` in short form, which each class reads its own way. */
    private class Le(val want: Int, val leZero: Boolean)

    /** A short Le, or an extended one of 256 at most: ApduStudio's limit (§8.5); null for any other form. */
    private fun readForm(apdu: ByteArray): Le? {
        val form = ApduForm.of(apdu)
        if (form.case != "2S" && form.case != "2E") return null
        if (form.ne > MAX_READ) return null
        return Le(form.ne, form.case == "2S" && apdu[4].u() == 0)
    }

    /** `MifareUltralight`: Le bytes from page P1-P2 on, 4 pages a call; Le `00`, one call. Pages go from 0 to 255. */
    private suspend fun readPages(apdu: ByteArray, reach: StorageReach): ByteArray {
        val le = readForm(apdu) ?: return sw(0x6700)
        val first = p1p2(apdu)
        if (first > LAST_PAGE) return sw(0x6A82)
        val want = if (le.leZero) PAGES_READ * PAGE else le.want
        // What lies beyond page 255 is left out: a read past it gives what was read, and 62 82.
        val target = minOf(want, (LAST_PAGE + 1 - first) * PAGE)
        val data = ByteArrayOutputStream()
        var page = first
        while (data.size() < target) {
            val read = reach.call { readPages(page, it) }
            if (read == null || read.size != PAGES_READ * PAGE) return sw(0x6F00)
            data.write(read, 0, minOf(read.size, (LAST_PAGE + 1 - page) * PAGE))
            page += PAGES_READ
        }
        return data.toByteArray().copyOf(target) + sw(if (target < want) 0x6282 else 0x9000)
    }

    /** `MifareClassic`: block P1-P2, 16 bytes; a block of the sector authenticated only. */
    private suspend fun readBlock(apdu: ByteArray, reach: StorageReach): ByteArray {
        val le = readForm(apdu) ?: return sw(0x6700)
        val block = p1p2(apdu)
        // Android takes 256 blocks at most; its count of a card's blocks is a guess, and bounds nothing.
        if (block > LAST_BLOCK) return sw(0x6A82)
        if (sector != ClassicFacts.sectorOf(block)) return sw(0x6982)
        val want = if (le.leZero) BLOCK else le.want
        if (want > BLOCK) return sw(0x6C00 or BLOCK)
        val read = reach.call { readBlock(block, it) }
        if (read == null || read.size != BLOCK) {
            sector = null
            return sw(0x6F00)
        }
        return read.copyOf(want) + sw(0x9000)
    }

    /**
     * `NfcV` (§8.6): Le bytes from block P1-P2 on, a frame a block; Le `00`, to the end of the
     * memory, 256 bytes at most. The end is what the card says; a read in part never passes for
     * a whole one.
     */
    private suspend fun readBlocks(apdu: ByteArray, reach: StorageReach): ByteArray {
        val le = readForm(apdu) ?: return sw(0x6700)
        val first = p1p2(apdu)
        val want = if (le.leZero) MAX_READ else le.want
        val data = ByteArrayOutputStream()
        var block = first
        while (data.size() < want) {
            when (val read = blockV(block, lastRead = if (block > first) block - 1 else null, reach)) {
                is BlockV.Read -> {
                    data.write(read.data, 0, read.data.size)
                    block++
                }
                BlockV.End -> return when {
                    data.size() == 0 -> sw(0x6A82)
                    le.leZero -> data.toByteArray() + sw(0x9000)
                    else -> data.toByteArray() + sw(0x6282)
                }
                is BlockV.Refused -> return sw(read.sw)
            }
        }
        return data.toByteArray().copyOf(want) + sw(0x9000)
    }

    /** An NFC-V card's block, read: its data, the end of the memory, or the status word of what refused it. */
    private sealed interface BlockV {
        class Read(val data: ByteArray) : BlockV

        data object End : BlockV

        class Refused(val sw: Int) : BlockV
    }

    /**
     * Block [block] of an NFC-V card (§8.6). Error `10` says the card doesn't have it; another
     * error, or a call that failed, has the phone ask once for the number of blocks, and the
     * memory ends before it. A number that denies [lastRead], a block this command has just
     * read, counts as none.
     */
    private suspend fun blockV(block: Int, lastRead: Int?, reach: StorageReach): BlockV {
        // No frame names a block past 65,535: the memory ends there.
        if (block > 0xFFFF) return BlockV.End
        val answer = reach.call { transceive(frameV(if (block <= 0xFF) 0x20 else 0x30, block), it) }
        val error = when (val read = parseV(answer, needsData = true)) {
            is AnswerV.Done -> {
                blockSize = read.data.size
                return BlockV.Read(read.data)
            }
            is AnswerV.Error -> read.code
            AnswerV.Failed -> null
        }
        if (error == 0x10) return BlockV.End
        val blocks = blockCount(reach)?.takeIf { lastRead == null || it > lastRead }
        if (blocks != null && block >= blocks) return BlockV.End
        return BlockV.Refused(statusOf(error))
    }

    /**
     * The number of blocks an NFC-V card gives to Get System Information, when bit 2 of its
     * information flags says the memory's size is there: the byte after the UID, the DSFID and
     * the AFI that bits 0 and 1 announce, plus 1. Null for none.
     */
    private suspend fun blockCount(reach: StorageReach): Int? {
        val answer = reach.call { transceive(frameV(0x2B, null), it) } ?: return null
        if (answer.size < 2 || answer[0].u() and 0x01 != 0) return null
        val info = answer[1].u()
        if (info and 0x04 == 0) return null
        var at = 2 + facts.uid.size
        if (info and 0x01 != 0) at++
        if (info and 0x02 != 0) at++
        return answer.getOrNull(at)?.let { it.u() + 1 }
    }

    // UPDATE BINARY (part 3, §3.2.2.1.9): a short Lc and no Le.

    private fun writeForm(apdu: ByteArray): ByteArray? =
        if (ApduForm.of(apdu).case == "3S") apdu.copyOfRange(5, apdu.size) else null

    /** `MifareUltralight`: page P1-P2, 4 bytes. */
    private suspend fun writePage(apdu: ByteArray, reach: StorageReach): ByteArray {
        val data = writeForm(apdu) ?: return sw(0x6700)
        val page = p1p2(apdu)
        if (page > LAST_PAGE) return sw(0x6A82)
        if (data.size != PAGE) return sw(0x6700)
        return if (reach.call { writePage(page, data, it) } != null) sw(0x9000) else sw(0x6F00)
    }

    /** `MifareClassic`: block P1-P2, 16 bytes; a block of the sector authenticated only. */
    private suspend fun writeBlock(apdu: ByteArray, reach: StorageReach): ByteArray {
        val data = writeForm(apdu) ?: return sw(0x6700)
        val block = p1p2(apdu)
        if (block > LAST_BLOCK) return sw(0x6A82)
        if (sector != ClassicFacts.sectorOf(block)) return sw(0x6982)
        if (data.size != BLOCK) return sw(0x6700)
        if (reach.call { writeBlock(block, data, it) } != null) return sw(0x9000)
        sector = null
        return sw(0x6F00)
    }

    /**
     * `NfcV` (§8.6): block P1-P2, as many bytes as a block has. Not knowing that yet, the phone
     * reads the block first; if that doesn't give it, its status word is the answer, and nothing
     * is written. A write without an answer may have been done (`6F 00`).
     */
    private suspend fun writeBlockV(apdu: ByteArray, reach: StorageReach): ByteArray {
        val data = writeForm(apdu) ?: return sw(0x6700)
        val block = p1p2(apdu)
        val size = blockSize ?: when (val read = blockV(block, lastRead = null, reach)) {
            is BlockV.Read -> read.data.size
            BlockV.End -> return sw(0x6A82)
            is BlockV.Refused -> return sw(read.sw)
        }
        if (data.size != size) return sw(0x6700)
        val answer = reach.call { transceive(frameV(if (block <= 0xFF) 0x21 else 0x31, block) + data, it) }
        return when (val written = parseV(answer, needsData = false)) {
            is AnswerV.Done -> sw(0x9000)
            is AnswerV.Error -> sw(statusOf(written.code))
            AnswerV.Failed -> sw(0x6F00)
        }
    }

    /** An NFC-V card's answer: its data, its error's code, or neither, which counts as a call that failed (§8.6). */
    private sealed interface AnswerV {
        class Done(val data: ByteArray) : AnswerV

        class Error(val code: Int) : AnswerV

        data object Failed : AnswerV
    }

    /** An answer begins with its flags: bit 0 set says an error, whose code is the next byte; clear, the data follow. */
    private fun parseV(answer: ByteArray?, needsData: Boolean): AnswerV = when {
        answer == null || answer.isEmpty() -> AnswerV.Failed
        answer[0].u() and 0x01 != 0 -> if (answer.size >= 2) AnswerV.Error(answer[1].u()) else AnswerV.Failed
        needsData && answer.size < 2 -> AnswerV.Failed
        else -> AnswerV.Done(answer.copyOfRange(1, answer.size))
    }

    /**
     * An ISO/IEC 15693-3 frame for this card (§8.6): the flags `22` (the high data rate, the
     * card addressed by its UID), [command], the UID as Android gives it, then [block] in one
     * byte up to 255, in two from 256, least significant first.
     */
    private fun frameV(command: Int, block: Int?): ByteArray {
        val number = when {
            block == null -> ByteArray(0)
            block <= 0xFF -> byteArrayOf(block.toByte())
            else -> byteArrayOf(block.toByte(), (block shr 8).toByte())
        }
        return byteArrayOf(0x22, command.toByte()) + facts.uid + number
    }

    /** The status word of an NFC-V card's error (§8.6); null, a call that failed. */
    private fun statusOf(error: Int?): Int = when (error) {
        0x01 -> 0x6A81
        0x10 -> 0x6A82
        0x12 -> 0x6986
        0x13 -> 0x6581
        0x15 -> 0x6982
        else -> 0x6F00
    }

    // LOAD KEYS and GENERAL AUTHENTICATE (part 3, §3.2.2.1.4 and §3.2.2.1.6).

    /** A key in the phone's memory, with no call: a card key of 6 bytes, sent plain, kept for the link. */
    private fun loadKey(apdu: ByteArray): ByteArray {
        val key = writeForm(apdu) ?: return sw(0x6700)
        val p1 = apdu[2].u()
        when {
            p1 and 0x80 != 0 -> return sw(0x6983)
            p1 and 0x40 != 0 -> return sw(0x6985)
            p1 and 0x20 != 0 -> return sw(0x6987)
            // The low four bits don't count, as part 3 says.
            p1 and 0x10 != 0 -> return sw(0x6B00)
        }
        val number = apdu[3].u()
        if (number >= Keys.COUNT) return sw(0x6988)
        if (key.size != KEY) return sw(0x6989)
        keys.load(number, key)
        return sw(0x9000)
    }

    /** `MifareClassic`: the sector of a block, with key A (`60`) or key B (`61`) loaded under a number. */
    private suspend fun authenticate(apdu: ByteArray, reach: StorageReach): ByteArray {
        if (apdu.size != 10 || apdu[4].u() != 0x05) return sw(0x6700)
        if (p1p2(apdu) != 0) return sw(0x6B00)
        if (apdu[5].u() != 0x01) return sw(0x6A80)
        val type = apdu[8].u()
        if (type != KEY_A && type != KEY_B) return sw(0x6986)
        val block = (apdu[6].u() shl 8) or apdu[7].u()
        if (block > LAST_BLOCK) return sw(0x6581)
        val number = apdu[9].u()
        if (number >= Keys.COUNT) return sw(0x6988)
        val key = keys[number] ?: return sw(0x6984)
        // A sector the card doesn't have is the card's to refuse, as any authentication.
        val wanted = ClassicFacts.sectorOf(block)
        // The card keeps one sector authenticated: any authentication forgets the one before.
        sector = null
        return when (reach.call { authenticate(wanted, type == KEY_B, key, it) }) {
            true -> {
                sector = wanted
                sw(0x9000)
            }
            false -> sw(0x6982)
            null -> sw(0x6F00)
        }
    }

    // FF C2: the transparent exchange of PC/SC's supplement for contactless cards (§8.7).

    /**
     * MANAGE SESSION (P2 `00`) and TRANSPARENT EXCHANGE (P2 `01`). Their data are BER-TLV
     * objects, all read before anything is done; the answer is the generic error status
     * `C0 03 nn SW1 SW2`, what the command gives, then `90 00`.
     */
    private suspend fun envelope(apdu: ByteArray, reach: StorageReach): ByteArray {
        val p1 = apdu[2].u()
        val p2 = apdu[3].u()
        if (p1 != 0 || p2 > 3) return sw(0x6B00)
        // Switch protocol and increment or decrement: not on a phone.
        if (p2 == 2 || p2 == 3) return sw(0x6A81)
        // After an authentication, a MIFARE Classic card's frames are the NFC controller's business.
        if (p2 == 1 && facts.served == Served.MIFARE_CLASSIC) return sw(0x6A81)
        val form = ApduForm.of(apdu)
        if (form.case !in DATA_CASES) return sw(0x6700)
        val start = if (form.extended) 7 else 5
        val objects = Tlv.read(apdu.copyOfRange(start, start + form.nc)) ?: return status(0, 0x6A80)
        return if (p2 == 0) session(objects) else exchange(objects, reach)
    }

    /**
     * The start and the end of a session, during which the phone leaves out its own check of the
     * card (§8.2), and the supplement's version, 1.0. Nothing changes unless every object is taken.
     */
    private fun session(objects: List<Tlv>): ByteArray {
        val out = ByteArrayOutputStream()
        val seen = mutableSetOf<Int>()
        var open = session
        for ((i, o) in objects.withIndex()) {
            val n = i + 1
            if (!seen.add(o.tag)) return status(n, 0x6A81)
            when (o.tag) {
                TAG_VERSION -> {
                    if (o.value.size != 3) return status(n, 0x6700)
                    out.write(VERSION, 0, VERSION.size)
                }
                TAG_START, TAG_END -> {
                    if (o.value.isNotEmpty()) return status(n, 0x6700)
                    open = o.tag == TAG_START
                }
                else -> return status(n, 0x6A81)
            }
        }
        session = open
        return status(0, 0x9000).copyOf(5) + out.toByteArray() + sw(0x9000)
    }

    /** A frame the application built, sent as it came by `transceive`, and the card's answer as Android gives it. */
    private suspend fun exchange(objects: List<Tlv>, reach: StorageReach): ByteArray {
        var frame: ByteArray? = null
        var frameAt = 0
        var timerUs: Long? = null
        val seen = mutableSetOf<Int>()
        for ((i, o) in objects.withIndex()) {
            val n = i + 1
            if (!seen.add(o.tag)) return status(n, 0x6A81)
            val v = o.value
            when (o.tag) {
                TAG_FRAME -> {
                    if (v.size !in 1..maxFrame) return status(n, 0x6700)
                    frame = v
                    frameAt = n
                }
                TAG_TIMER -> {
                    if (v.size != 4) return status(n, 0x6700)
                    timerUs = (v[0].u().toLong()) or (v[1].u().toLong() shl 8) or (v[2].u().toLong() shl 16) or (v[3].u().toLong() shl 24)
                }
                // Android adds and checks the CRC and the parity.
                TAG_FRAMING -> {
                    if (v.size != 2) return status(n, 0x6700)
                    if (v[0].toInt() != 0 || v[1].toInt() != 0) return status(n, 0x6A81)
                }
                // Whole bytes only.
                TAG_TX_BITS, TAG_RX_BITS -> {
                    if (v.size != 1) return status(n, 0x6700)
                    if (v[0].toInt() != 0) return status(n, 0x6A81)
                }
                else -> return status(n, 0x6A81)
            }
        }
        val sent = frame ?: return status(0, 0x6A80)
        exchanged = true
        // No answer from the card, the card still there: 64 01, the frame's object named.
        val answer = reach.call(timerUs) { transceive(sent, it) } ?: return status(frameAt, 0x6401)
        return status(0, 0x9000).copyOf(5) + byteArrayOf(TAG_ANSWER.toByte()) + Tlv.length(answer.size) + answer + sw(0x9000)
    }

    /** `C0 03 nn SW1 SW2`, then `90 00`: the generic error status, [n] the object refused, from 1, or 0. */
    private fun status(n: Int, word: Int) = byteArrayOf(0xC0.toByte(), 0x03, n.toByte()) + sw(word) + sw(0x9000)

    private fun p1p2(apdu: ByteArray) = (apdu[2].u() shl 8) or apdu[3].u()

    private fun sw(value: Int) = Pcsc.sw(value)

    private fun Byte.u() = toInt() and 0xFF

    private companion object {
        /** ApduStudio's limit for a READ BINARY (§8.5): a script reads on from there. */
        const val MAX_READ = 256

        /** A MIFARE Ultralight card's pages: 4 bytes, read 4 at a time, numbered up to 255. */
        const val PAGE = 4
        const val PAGES_READ = 4
        const val LAST_PAGE = 255

        /** A MIFARE Classic card's block, and the last block Android takes. */
        const val BLOCK = 16
        const val LAST_BLOCK = 255

        /** How long the phone leaves out its own check of the card (§8.2): a sector or a session held, a transparent exchange's pair. */
        const val HELD_QUIET_MS = 30_000L
        const val EXCHANGE_QUIET_MS = 3_000L

        /** A card key's length, and part 3's key types: A, B. */
        const val KEY = 6
        const val KEY_A = 0x60
        const val KEY_B = 0x61

        /** The forms with data: FF C2's, short or extended, with or without Le. */
        val DATA_CASES = setOf("3S", "4S", "3E", "4E")

        /** MANAGE SESSION's objects: the version, the start, the end. */
        const val TAG_VERSION = 0x80
        const val TAG_START = 0x81
        const val TAG_END = 0x82

        /** Version 1.0 of the supplement, as MANAGE SESSION gives it. */
        val VERSION = byteArrayOf(0x80.toByte(), 0x03, 0x01, 0x00, 0x00)

        /** TRANSPARENT EXCHANGE's objects: the frame, the timer, the framing, the bits sent and received, the answer. */
        const val TAG_FRAME = 0x95
        const val TAG_TIMER = 0x5F46
        const val TAG_FRAMING = 0x90
        const val TAG_TX_BITS = 0x91
        const val TAG_RX_BITS = 0x92
        const val TAG_ANSWER = 0x97
    }
}

/** A BER-TLV data object (ISO/IEC 8825-1, as ISO/IEC 7816-4 uses it): its tag, as an integer of its bytes, and its value. */
class Tlv(val tag: Int, val value: ByteArray) {
    companion object {
        /** The objects [data] holds, one after the other; null when they aren't BER-TLV. */
        fun read(data: ByteArray): List<Tlv>? {
            val objects = mutableListOf<Tlv>()
            var i = 0
            while (i < data.size) {
                var tag = data[i++].toInt() and 0xFF
                // A 00 or FF where a tag should be isn't an object: no padding between them.
                if (tag == 0x00 || tag == 0xFF) return null
                if (tag and 0x1F == 0x1F) {
                    // Further bytes of the tag, while bit 8 is set: three bytes at most here.
                    var more: Int
                    var bytes = 1
                    do {
                        if (i >= data.size || ++bytes > 3) return null
                        more = data[i++].toInt() and 0xFF
                        tag = (tag shl 8) or more
                    } while (more and 0x80 != 0)
                }
                if (i >= data.size) return null
                val first = data[i++].toInt() and 0xFF
                val length = when {
                    first < 0x80 -> first
                    // Any of BER's definite forms, a longer one than needed included.
                    first in 0x81..0xFE -> {
                        var l = 0
                        repeat(first - 0x80) {
                            if (i >= data.size) return null
                            l = (l shl 8) or (data[i++].toInt() and 0xFF)
                            // Longer than the data, whatever bytes follow.
                            if (l > data.size) return null
                        }
                        l
                    }
                    // The indefinite form, and FF, which BER keeps.
                    else -> return null
                }
                if (length > data.size - i) return null
                objects += Tlv(tag, data.copyOfRange(i, i + length))
                i += length
            }
            return objects
        }

        /** A length as BER writes it: one byte up to 127, `81 xx` to 255, `82 xx xx` beyond. */
        fun length(n: Int): ByteArray = when {
            n < 0x80 -> byteArrayOf(n.toByte())
            n <= 0xFF -> byteArrayOf(0x81.toByte(), n.toByte())
            else -> byteArrayOf(0x82.toByte(), (n shr 8).toByte(), n.toByte())
        }
    }
}
