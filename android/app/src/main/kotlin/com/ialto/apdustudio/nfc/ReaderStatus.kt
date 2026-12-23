// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech

/** The technology's name, as the faceplate shows it: NFC-A, NFC-B, NFC-F, NFC-V. */
val Tech.label: String get() = "NFC-$word"

/**
 * The class of Android's that serves a card (phone-link.md §8.2), the first of these its tag
 * offers: the only one the phone connects to for the card's stay. [label]: as the faceplate
 * names it.
 */
enum class Served(val label: String) {
    /** An ISO-DEP card, of type A or B: its APDUs go to it as they come. */
    ISO_DEP("ISO-DEP"),

    /** The storage cards: the phone answers their commands itself (§8.5), through these classes. */
    MIFARE_CLASSIC("MIFARE CLASSIC"),
    MIFARE_ULTRALIGHT("MIFARE ULTRALIGHT"),
    NFC_V("NFC-V"),
    NFC_A("NFC-A"),
    NFC_B("NFC-B"),
    NFC_F("NFC-F"),
    ;

    val storage: Boolean get() = this != ISO_DEP
}

/** How `MifareClassic.getType()` types a card. */
enum class ClassicType { CLASSIC, PLUS, PRO, UNKNOWN }

/** What `MifareClassic` says of a card from its tag alone: its type, its size in bytes, its blocks. */
data class ClassicFacts(val type: ClassicType, val size: Int, val blocks: Int) {
    companion object {
        /** The sector of [block], as `MifareClassic.blockToSector` counts: 32 sectors of 4 blocks, then sectors of 16. */
        fun sectorOf(block: Int): Int = if (block < 128) block / 4 else 32 + (block - 128) / 16
    }
}

/** How `MifareUltralight.getType()` types a card. */
enum class UltralightType { ULTRALIGHT, ULTRALIGHT_C, UNKNOWN }

/**
 * What a card says of itself as it is activated, as Android's technologies give it without a
 * call to the NFC service: each technology's own fields, as values (phone-link.md §6.1, `card`),
 * and the class that serves it (§8.2) with what that class says of the card.
 */
class CardFacts(
    val tech: Tech,
    /** `Tag.getId()`: a type A or V card's UID, a type B card's PUPI, an NFC-F card's IDm. */
    val uid: ByteArray,
    /** Type A: `NfcA.getAtqa()`, in Android's order (§8.1), and the low byte of `getSak()`. */
    val atqa: ByteArray? = null,
    val sak: ByteArray? = null,
    /** Type B: `NfcB.getApplicationData()` and `getProtocolInfo()`. */
    val applicationData: ByteArray? = null,
    val protocolInfo: ByteArray? = null,
    /** Type F: `NfcF.getManufacturer()` (the PMm) and `getSystemCode()`. */
    val pmm: ByteArray? = null,
    val systemCode: ByteArray? = null,
    /** Type V: `NfcV.getDsfId()` and `getResponseFlags()`. */
    val dsfid: ByteArray? = null,
    val responseFlags: ByteArray? = null,
    /** A type A ISO-DEP card's historical bytes, from its ATS (`IsoDep.getHistoricalBytes()`). */
    val historical: ByteArray? = null,
    /**
     * A type B ISO-DEP card's higher-layer response to ATTRIB (`IsoDep.getHiLayerResponse()`),
     * which PC/SC part 3 doesn't pass on: `hi_layer_response` (§6.1).
     */
    val hiLayerResponse: ByteArray? = null,
    /** The classes Android offers for the card's memory (`Tag.getTechList()`): `storage_classes` (§6.1). */
    val storage: Set<StorageClass> = emptySet(),
    /** The class that serves the card (§8.2). */
    val served: Served = Served.ISO_DEP,
    /** Served by `MifareClassic`: its type, size and blocks. */
    val classic: ClassicFacts? = null,
    /** Served by `MifareUltralight`: its type. */
    val ultralight: UltralightType? = null,
) {
    /** The identifier's name in its standard, as the faceplate shows it. */
    val uidName: String
        get() = when (tech) {
            Tech.B -> "PUPI"
            Tech.F -> "IDM"
            else -> "UID"
        }

    /**
     * Why these facts don't fit the link's `card` message (phone-link.md §6.1), in words for the
     * person; null when they do. Such a card can't be announced: the phone shows it, and serves
     * it to no PC.
     */
    fun unfit(): String? {
        fun sized(name: String, bytes: ByteArray?, want: String, ok: (Int) -> Boolean) = when {
            bytes == null -> "it gave no $name"
            !ok(bytes.size) -> "its $name has ${bytes.size} ${if (bytes.size == 1) "byte" else "bytes"}, not $want"
            else -> null
        }
        if (uid.size > MAX_UID) return "its identifier has ${uid.size} bytes, more than $MAX_UID"
        // An IDm, and an ISO/IEC 15693 UID, have 8 bytes (§6.1).
        if ((tech == Tech.F || tech == Tech.V) && uid.size != 8) return "its identifier has ${uid.size} bytes, not 8"
        return when (tech) {
            Tech.A -> sized("ATQA", atqa, "2") { it == 2 } ?: sized("SAK", sak, "1") { it == 1 }
            Tech.B -> sized("application data", applicationData, "4") { it == 4 }
                ?: sized("protocol information", protocolInfo, "3 or more") { it >= 3 }
            Tech.F -> sized("PMm", pmm, "8") { it == 8 } ?: sized("system code", systemCode, "2") { it == 2 }
            Tech.V -> sized("DSFID", dsfid, "1") { it == 1 } ?: sized("response flags", responseFlags, "1") { it == 1 }
        }
    }

    companion object {
        /** The longest `uid` of a `card` message (§6.1). */
        const val MAX_UID = 10
    }
}

/** Whether the phone's NFC can read. */
enum class NfcPower { ON, OFF, ABSENT }

/** The card, as the faceplate shows it. */
sealed interface CardState {
    /** No card: none came since reader mode went on, or the reader stopped reading. */
    data object None : CardState

    /** A card told, in place since [sinceMs]; [number], its activation's, as told to the links. */
    data class InPlace(val info: CardInfo, val sinceMs: Long, val number: Long? = null) : CardState

    /** The card was lost; the phone looks for it again. */
    data class Looking(val lostAtMs: Long) : CardState

    /** A card whose facts don't fit the link's `card` message ([why]): no PC is told of it (§6.1). */
    data class Unfit(val facts: CardFacts, val why: String) : CardState

    /** A card was found, but couldn't be connected, even after reader mode went off and on. */
    data object Unreachable : CardState
}

/** What the NFC side knows: the faceplate's NFC lamp, its card bay and the phone's limits. */
data class ReaderStatus(
    val power: NfcPower = NfcPower.ON,
    val readerMode: Boolean = false,
    val card: CardState = CardState.None,
    /** When the card was lost, the latest last; the faceplate counts those of the last minute. */
    val losses: List<Long> = emptyList(),
    /** The limits read from the last card connected; Android gives them only with a card. */
    val limits: NfcLimits? = null,
    /** A call to the NFC service didn't come back in time. */
    val notAnswering: Boolean = false,
)

/** A card that came or went, for the sound, the vibration and TalkBack. */
enum class CardEvent { ARRIVED, LOST }

/** What the phone allows through ISO-DEP, as Android gives it once a card is connected. */
data class NfcLimits(
    /** The most bytes a command can have. */
    val maxTransceiveLength: Int,
    /** Whether extended APDUs go. */
    val extendedApdus: Boolean,
    /** The time out Android sets before the app changes it, in milliseconds. */
    val defaultTimeoutMs: Int,
)

/** What the class that serves a storage card allows, as Android gives it once the card is connected. */
data class FrameLimits(
    /** The longest frame the phone sends the card: `max_frame` (§6.1). */
    val maxFrame: Int,
    /** The class's own time limit for a call, in ms, before the app sets one; null for a class without (`NfcB`, `NfcV`). */
    val ownTimeoutMs: Int?,
)

/** A card in place, as the faceplate and ApduStudio see it. */
class CardInfo(
    val facts: CardFacts,
    /** Built by the app as PC/SC part 3 says. */
    val atr: ByteArray,
    /** An ISO-DEP card's: what the phone allows through ISO-DEP; null for a storage card. */
    val limits: NfcLimits?,
    /** A storage card's: what its class allows; null for an ISO-DEP card. */
    val frames: FrameLimits? = null,
)
