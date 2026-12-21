// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/** The readout's digits: what doesn't fit shows as dashes, never cut to its last digits. */
class SevenSegmentsTest {
    @Test
    fun aFigureFillsTheDigitsFromTheRightWithItsPoint() {
        val d = digitsOf("1.42")
        assertEquals(listOf("", "bc", "bcfg", "abdeg"), d.map { it.lit })
        assertEquals(listOf(false, true, false, false), d.map { it.point })
        assertEquals(4, digitsOf("12.35").size)
    }

    @Test
    fun moreDigitsThanTheReadoutHasShowDashes() {
        assertEquals(List(4) { "g" }, digitsOf("12345").map { it.lit })
        assertEquals(List(4) { "g" }, digitsOf("123.45").map { it.lit })
    }
}
