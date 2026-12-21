// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Bytes set out in lines for the past exchange's detail. */
class HexLinesTest {
    private fun bytes(n: Int) = (0 until n).map { String.format("%02X", it and 0xFF) }

    @Test
    fun oneLineHasNoOffsetAndEndsWithTheStatusWord() {
        assertEquals(listOf(HexLines.Line(null, "00 01 02", "90 00")), HexLines.of(bytes(3), 16, "90 00"))
    }

    @Test
    fun noBytesLeaveTheStatusWordAlone() {
        assertEquals(listOf(HexLines.Line(null, "", "6A 82")), HexLines.of(emptyList(), 16, "6A 82"))
        assertEquals(emptyList<HexLines.Line>(), HexLines.of(emptyList(), 16))
    }

    @Test
    fun severalLinesCarryTheirOffset() {
        val lines = HexLines.of(bytes(20), 16, "90 00")
        assertEquals(listOf("00", "10"), lines.map { it.offset })
        assertEquals("10 11 12 13", lines[1].bytes)
        assertEquals("90 00", lines[1].sw)
    }

    @Test
    fun aFullLastLineSendsTheStatusWordToALineOfItsOwn() {
        val lines = HexLines.of(bytes(256), 16, "90 00")
        assertEquals(17, lines.size)
        assertEquals("F0", lines[15].offset)
        assertEquals(HexLines.Line("  ", "", "90 00"), lines[16])
        // A line that fills exactly: no offsets, the status word below.
        assertEquals(listOf(HexLines.Line(null, bytes(16).joinToString(" ")), HexLines.Line(null, "", "90 00")), HexLines.of(bytes(16), 16, "90 00"))
    }

    @Test
    fun pastTwoHundredAndFiftySixBytesOffsetsHaveFourDigits() {
        val lines = HexLines.of(bytes(4_096), 16)
        assertEquals("0000", lines[0].offset)
        assertEquals("0FF0", lines.last().offset)
    }

    @Test
    fun theWidthSetsHowManyBytesALineHolds() {
        // An arrow, a 2-digit offset and its gap, then 16 bytes: 53 characters.
        assertEquals(16, HexLines.perLine(53, 256))
        assertEquals(8, HexLines.perLine(52, 256))
        assertEquals(8, HexLines.perLine(52, 20))
        // 4-digit offsets take 2 more.
        assertEquals(8, HexLines.perLine(54, 4_096))
        assertEquals(16, HexLines.perLine(55, 4_096))
        assertEquals(1, HexLines.perLine(5, 4))
    }

    /** A block that holds on one line has no offsets, unless the other block of its exchange needs them. */
    @Test
    fun aLineThatHoldsNeedsNoOffsetUnlessTheOtherBlockHasThem() {
        // A 9-byte command: 2 + 26 characters, one line at 28, offsets past it.
        assertTrue(HexLines.fits(28, 9))
        assertFalse(HexLines.fits(27, 9))
        // The status word counts as two bytes more.
        assertTrue(HexLines.fits(34, 9, sw = true))
        assertFalse(HexLines.fits(33, 9, sw = true))
        assertEquals(listOf(HexLines.Line("00", "00 01 02", "90 00")), HexLines.of(bytes(3), 16, "90 00", offsets = true))
        assertEquals(HexLines.Line("  ", "", "90 00"), HexLines.of(bytes(16), 16, "90 00", offsets = true).last())
    }
}
