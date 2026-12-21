// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Tech
import org.junit.Assert.assertEquals
import org.junit.Test

class PcscTest {
    private fun hex(b: ByteArray) = Hex.format(b)

    @Test
    fun typeACardsAtrFollowsPcscPart3() {
        // smartphone.md's example: historical bytes 41 50 44 55, check byte 05.
        assertEquals("3B 84 80 01 41 50 44 55 05", hex(Pcsc.atrTypeA(Hex.parse("41 50 44 55"))))
    }

    @Test
    fun typeACardWithoutHistoricalBytes() {
        assertEquals("3B 80 80 01 01", hex(Pcsc.atrTypeA(ByteArray(0))))
    }

    @Test
    fun atrKeepsFifteenHistoricalBytesAtMost() {
        val atr = Pcsc.atrTypeA(ByteArray(20) { 0x11 })
        assertEquals(0x8F, atr[1].toInt() and 0xFF)
        assertEquals(4 + 15 + 1, atr.size)
    }

    @Test
    fun typeBCardsAtrHasEightHistoricalBytesTheLastZero() {
        val atr = Pcsc.atrTypeB(Hex.parse("A1 23 45 67"), Hex.parse("00 80 71"))
        // T0 8 then the application data, the protocol information, and 00 for the MBLI unknown.
        assertEquals("3B 88 80 01 A1 23 45 67 00 80 71 00", hex(atr.copyOf(atr.size - 1)))
        var check = 0
        for (b in atr.drop(1)) check = check xor (b.toInt() and 0xFF)
        assertEquals("the XOR of T0 to TCK is 0", 0, check)
    }

    private val uid = Hex.parse("08 A1 23 45")
    private val historical = Hex.parse("41 50 44 55")

    private fun answer(command: String, tech: Tech = Tech.A) =
        hex(Pcsc.answerClassFf(Hex.parse(command), CardFacts(tech, uid, historical = historical.takeIf { tech == Tech.A })))

    @Test
    fun getDataGivesTheUid() {
        assertEquals("08 A1 23 45 90 00", answer("FF CA 00 00 00"))
        assertEquals("08 A1 23 45 90 00", answer("FF CA 00 00 04"))
    }

    @Test
    fun getDataGivesTypeAHistoricalBytes() {
        assertEquals("41 50 44 55 90 00", answer("FF CA 01 00 00"))
    }

    @Test
    fun typeBCardHasNoHistoricalBytesToGet() {
        assertEquals("6A 81", answer("FF CA 01 00 00", Tech.B))
    }

    @Test
    fun leShorterThanTheDataSaysTheLength() {
        assertEquals("6C 04", answer("FF CA 00 00 02"))
    }

    @Test
    fun leLongerThanTheDataSaysTheEndCameFirst() {
        assertEquals("08 A1 23 45 62 82", answer("FF CA 00 00 10"))
    }

    /** Part 3's GET DATA has a short Le only: an extended form is a wrong length (phone-link.md §8.4). */
    @Test
    fun aGetDataOfAnotherFormIsAWrongLength() {
        assertEquals("67 00", answer("FF CA 00 00"))
        assertEquals("67 00", answer("FF CA 00 00 01 00"))
        assertEquals("67 00", answer("FF CA 00 00 00 00 00"))
    }

    @Test
    fun wrongP1OrP2() {
        assertEquals("6B 00", answer("FF CA 02 00 00"))
        assertEquals("6B 00", answer("FF CA 00 01 00"))
    }

    /** The other commands of part 3, for storage cards, reach no card through a phone. */
    @Test
    fun otherInstructionsAreNotSupported() {
        assertEquals("6A 81", answer("FF 82 00 00 06 FF FF FF FF FF FF"))
        assertEquals("6A 81", answer("FF B0 00 00 10"))
        assertEquals("6A 81", answer("FF 00 00 00 00"))
    }
}
