// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Tech

/**
 * What PC/SC part 3 asks of a contactless reader, done by the app: the ATR it builds for a card
 * (phone-link.md §8.3), and the GET DATA command (class FF) it answers itself for every card
 * (§8.4). The other class FF commands, a storage card's, are [StorageCard]'s.
 */
object Pcsc {

    /** PC/SC part 3 lets T0 count 15 historical bytes at most: an ATS's further bytes are left out. */
    const val MAX_HISTORICAL_BYTES = 15

    /** The ATR of the card [facts] describes, by the class that serves it (§8.3). */
    fun atr(facts: CardFacts): ByteArray = when (facts.served) {
        Served.ISO_DEP -> if (facts.tech == Tech.A) {
            atrTypeA(facts.historical ?: ByteArray(0))
        } else {
            atrTypeB(facts.applicationData ?: ByteArray(4), facts.protocolInfo ?: ByteArray(3))
        }
        else -> atrStorage(facts)
    }

    /**
     * The ATR of a type A card: `3B 8n 80 01`, the n historical bytes of its ATS, and the check
     * byte, the XOR of every byte after `3B`.
     */
    fun atrTypeA(historicalBytes: ByteArray): ByteArray = atr(historicalBytes.copyOf(minOf(historicalBytes.size, MAX_HISTORICAL_BYTES)))

    /**
     * The ATR of a type B card: eight historical bytes, the application data and protocol
     * information of its ATQB (the first 3 bytes of 3 or more), then a byte whose high nibble is the MBLI of the ATTRIB exchange.
     * Android doesn't give the MBLI: that byte is 0.
     */
    fun atrTypeB(applicationData: ByteArray, protocolInfo: ByteArray): ByteArray {
        require(applicationData.size == 4) { "A type B card's application data has 4 bytes, not ${applicationData.size}." }
        require(protocolInfo.size >= 3) { "A type B card's protocol information has 3 bytes or more, not ${protocolInfo.size}." }
        return atr(applicationData + protocolInfo.copyOf(3) + byteArrayOf(0))
    }

    /**
     * The ATR of a storage card, as part 3 lays it out (§3.1.3.2.3.2, table 3-6): 15 historical
     * bytes, `80 4F 0C`, PC/SC's RID, the standard (SS) and the card's name (NN NN) by the tables
     * of part 3's supplement, then 4 bytes of 0. The name is Android's classification: the phone
     * sends the card nothing to learn it.
     */
    fun atrStorage(facts: CardFacts): ByteArray {
        val (standard, name) = when (facts.served) {
            Served.MIFARE_CLASSIC -> STANDARD_14443_3A to classicName(facts.classic)
            Served.MIFARE_ULTRALIGHT -> STANDARD_14443_3A to when (facts.ultralight) {
                UltralightType.ULTRALIGHT -> NAME_ULTRALIGHT
                UltralightType.ULTRALIGHT_C -> NAME_ULTRALIGHT_C
                else -> NAME_NONE
            }
            Served.NFC_A -> STANDARD_14443_3A to NAME_NONE
            Served.NFC_B -> STANDARD_14443_3B to NAME_NONE
            Served.NFC_F -> STANDARD_FELICA to NAME_FELICA
            Served.NFC_V -> STANDARD_15693_3 to NAME_NONE
            Served.ISO_DEP -> throw IllegalArgumentException("An ISO-DEP card's ATR isn't a storage card's.")
        }
        val historical = byteArrayOf(0x80.toByte(), 0x4F, 0x0C) + PCSC_RID +
            byteArrayOf(standard.toByte(), (name shr 8).toByte(), name.toByte(), 0, 0, 0, 0)
        return atr(historical)
    }

    /** A MIFARE Classic card's name, by the size Android gives a card it types as Classic. */
    private fun classicName(classic: ClassicFacts?): Int = when {
        classic?.type != ClassicType.CLASSIC -> NAME_NONE
        classic.size == 320 -> NAME_CLASSIC_320
        classic.size == 1_024 -> NAME_CLASSIC_1K
        classic.size == 4_096 -> NAME_CLASSIC_4K
        else -> NAME_NONE
    }

    private fun atr(historical: ByteArray): ByteArray {
        val body = byteArrayOf((0x80 or historical.size).toByte(), 0x80.toByte(), 0x01) + historical
        var check = 0
        for (b in body) check = check xor (b.toInt() and 0xFF)
        return byteArrayOf(0x3B) + body + byteArrayOf(check.toByte())
    }

    fun isClassFf(command: ByteArray): Boolean = command.isNotEmpty() && command[0] == 0xFF.toByte()

    /**
     * The answer to a command of class FF for an ISO-DEP card, which never reaches the card
     * (§8.4): GET DATA, and `6A 81`, function not supported, for any other instruction.
     */
    fun answerIsoDep(command: ByteArray, card: CardFacts): ByteArray =
        if (command.size >= 2 && command[1] == INS_GET_DATA) getData(command, card) else sw(0x6A81)

    /**
     * GET DATA (`FF CA`; part 3, §3.2.2.1.3), the same for every card (§8.4). Its checks, in this
     * order: a form other than 5 bytes with a short Le, `67 00`; P2 other than `00` or P1 not in
     * the table, `6B 00`; a fact the card's kind doesn't have, or that Android didn't give, and an
     * empty UID, `6A 81`. Then Le `00` or the data's length gives the data and `90 00`, a longer Le
     * the data and `62 82`, a shorter one `6C xx` alone. Part 3 defines P1 `00` and `01`; `F0` to
     * `F8` are ApduStudio's own, the facts of the `card` message (§6.1).
     */
    fun getData(command: ByteArray, card: CardFacts): ByteArray {
        if (command.size != 5) return sw(0x6700)
        val p1 = command[2].toInt() and 0xFF
        if (command[3].toInt() != 0 || (p1 > 1 && p1 !in 0xF0..0xF8)) return sw(0x6B00)
        val isoDep = card.served == Served.ISO_DEP
        val data = when (p1) {
            0x00 -> card.uid.takeIf { it.isNotEmpty() }
            0x01 -> if (isoDep && card.tech == Tech.A) card.historical ?: ByteArray(0) else null
            0xF0 -> card.atqa.takeIf { card.tech == Tech.A }
            0xF1 -> card.sak.takeIf { card.tech == Tech.A }
            0xF2 -> card.applicationData.takeIf { card.tech == Tech.B }
            0xF3 -> card.protocolInfo.takeIf { card.tech == Tech.B }
            0xF4 -> card.pmm.takeIf { card.tech == Tech.F }
            0xF5 -> card.systemCode.takeIf { card.tech == Tech.F }
            0xF6 -> card.dsfid.takeIf { card.tech == Tech.V }
            0xF7 -> card.responseFlags.takeIf { card.tech == Tech.V }
            // Android gives none, null or no bytes, for some cards: as for the `card` message.
            else -> card.hiLayerResponse.takeIf { isoDep && card.tech == Tech.B && it?.isNotEmpty() == true }
        } ?: return sw(0x6A81)
        val le = command[4].toInt() and 0xFF
        return when {
            le == 0 || le == data.size -> data + sw(0x9000)
            le > data.size -> data + sw(0x6282)
            else -> sw(0x6C00 or data.size)
        }
    }

    fun sw(value: Int) = byteArrayOf((value shr 8).toByte(), value.toByte())

    private const val INS_GET_DATA = 0xCA.toByte()

    /** PC/SC's RID, which a storage card's ATR names. */
    private val PCSC_RID = byteArrayOf(0xA0.toByte(), 0x00, 0x00, 0x03, 0x06)

    /** The standards of part 3's supplement, by SS. */
    private const val STANDARD_14443_3A = 0x03
    private const val STANDARD_14443_3B = 0x07
    private const val STANDARD_15693_3 = 0x0B
    private const val STANDARD_FELICA = 0x11

    /** The cards' names of part 3's supplement, by NN NN. */
    private const val NAME_NONE = 0x0000
    private const val NAME_CLASSIC_1K = 0x0001
    private const val NAME_CLASSIC_4K = 0x0002
    private const val NAME_ULTRALIGHT = 0x0003
    private const val NAME_CLASSIC_320 = 0x0026
    private const val NAME_ULTRALIGHT_C = 0x003A
    private const val NAME_FELICA = 0x003B
}
