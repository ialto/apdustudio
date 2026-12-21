// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Tech
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which cards a `card` message can carry (phone-link.md §6.1), and the words for one it can't. */
class CardFactsTest {
    private fun b(hex: String) = Hex.parse(hex)

    @Test
    fun theTranscriptsCardsFit() {
        assertNull(CardFacts(Tech.A, b("08 A1 23 45"), atqa = b("04 00"), sak = b("20")).unfit())
        assertNull(CardFacts(Tech.B, b("1A 2B 3C 4D"), applicationData = b("A1 23 45 67"), protocolInfo = b("00 81 71")).unfit())
        assertNull(CardFacts(Tech.B, b("1A 2B 3C 4D"), applicationData = b("A1 23 45 67"), protocolInfo = b("00 81 71 41")).unfit())
        assertNull(CardFacts(Tech.F, b("F0 41 A1 23 45 67 89 AB"), pmm = b("A1 23 45 67 89 AB CD EF"), systemCode = b("A1 23")).unfit())
        assertNull(CardFacts(Tech.V, b("A1 23 45 67 89 AB 41 F0"), dsfid = b("00"), responseFlags = b("00")).unfit())
        // No identifier at all is a size the message takes (0 to 10 bytes).
        assertNull(CardFacts(Tech.A, ByteArray(0), atqa = b("04 00"), sak = b("20")).unfit())
    }

    @Test
    fun eachFieldOutOfItsSizeSaysWhich() {
        assertEquals(
            "its identifier has 11 bytes, more than 10",
            CardFacts(Tech.A, ByteArray(11), atqa = b("04 00"), sak = b("20")).unfit(),
        )
        assertEquals("its ATQA has 1 byte, not 2", CardFacts(Tech.A, b("08 A1 23 45"), atqa = b("04"), sak = b("20")).unfit())
        assertEquals("it gave no SAK", CardFacts(Tech.A, b("08 A1 23 45"), atqa = b("04 00")).unfit())
        assertEquals(
            "its application data has 2 bytes, not 4",
            CardFacts(Tech.B, b("1A 2B 3C 4D"), applicationData = b("A1 23"), protocolInfo = b("00 81 71")).unfit(),
        )
        assertEquals(
            "its protocol information has 2 bytes, not 3 or more",
            CardFacts(Tech.B, b("1A 2B 3C 4D"), applicationData = b("A1 23 45 67"), protocolInfo = b("00 81")).unfit(),
        )
        assertEquals("it gave no application data", CardFacts(Tech.B, b("1A 2B 3C 4D"), protocolInfo = b("00 81 71")).unfit())
        assertEquals(
            "its PMm has 7 bytes, not 8",
            CardFacts(Tech.F, b("F0 41 A1 23 45 67 89 AB"), pmm = b("A1 23 45 67 89 AB CD"), systemCode = b("A1 23")).unfit(),
        )
        assertEquals(
            "its system code has 1 byte, not 2",
            CardFacts(Tech.F, b("F0 41 A1 23 45 67 89 AB"), pmm = b("A1 23 45 67 89 AB CD EF"), systemCode = b("A1")).unfit(),
        )
        assertEquals("it gave no response flags", CardFacts(Tech.V, b("A1 23 45 67 89 AB 41 F0"), dsfid = b("00")).unfit())
    }
}
