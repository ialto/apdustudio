// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Tech

/**
 * What PC/SC part 3 asks of a contactless reader, done by the app: the ATR it builds for an
 * ISO/IEC 14443-4 card, and the GET DATA command (class FF) it answers itself.
 */
object Pcsc {

    /** PC/SC part 3 lets T0 count 15 historical bytes at most: an ATS's further bytes are left out. */
    const val MAX_HISTORICAL_BYTES = 15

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

    private fun atr(historical: ByteArray): ByteArray {
        val body = byteArrayOf((0x80 or historical.size).toByte(), 0x80.toByte(), 0x01) + historical
        var check = 0
        for (b in body) check = check xor (b.toInt() and 0xFF)
        return byteArrayOf(0x3B) + body + byteArrayOf(check.toByte())
    }

    fun isClassFf(command: ByteArray): Boolean = command.isNotEmpty() && command[0] == 0xFF.toByte()

    /**
     * The answer to a command of class FF, which never reaches the card (phone-link.md §8.4).
     * Every class FF command is answered here, whatever the card: version 2 adds a handler for
     * each kind of card (PC/SC part 3's commands for storage cards) beside GET DATA's. Of
     * PC/SC part 3's commands, the app does GET DATA (`FF CA`): the card's identifier (P1 `00`)
     * or a type A card's historical bytes (P1 `01`). Its checks, in this order: an instruction
     * other than `CA`, `6A 81`; a form other than 5 bytes with a short Le, `67 00`; P1 or P2
     * out of range, `6B 00`; no data, `6A 81`. Then Le `00` or the data's length gives the data
     * and `90 00`, a longer Le the data and `62 82`, a shorter one `6C xx` alone.
     */
    fun answerClassFf(command: ByteArray, card: CardFacts): ByteArray {
        if (command.size < 2 || command[1] != 0xCA.toByte()) return sw(0x6A81)
        if (command.size != 5) return sw(0x6700)
        val p1 = command[2].toInt() and 0xFF
        if (command[3].toInt() != 0 || p1 > 1) return sw(0x6B00)
        val data = when {
            p1 == 0 -> card.uid
            card.tech == Tech.A -> card.historical ?: ByteArray(0)
            // Part 3 defines P1 `01` for type A's ATS only.
            else -> return sw(0x6A81)
        }
        if (p1 == 0 && data.isEmpty()) return sw(0x6A81)
        val le = command[4].toInt() and 0xFF
        return when {
            le == 0 || le == data.size -> data + sw(0x9000)
            le > data.size -> data + sw(0x6282)
            else -> sw(0x6C00 or data.size)
        }
    }

    private fun sw(value: Int) = byteArrayOf((value shr 8).toByte(), value.toByte())
}
