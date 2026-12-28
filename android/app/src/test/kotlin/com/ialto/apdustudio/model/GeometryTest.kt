// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.nfc.Antenna
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.PhoneInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GeometryTest {
    private val pixel6Antenna = Antenna.Declared(36, 51, 72, 157)

    /** The Pixel 6's screen: 1080 by 2400 pixels at about 411 per inch. */
    private val pixel6Screen = ScreenGeometry(1080, 2400, 411f, 411f)

    @Test
    fun onThePixel6TheAntennaFallsAThirdDownInTheMiddle() {
        val (x, y) = AntennaMark.onScreen(pixel6Antenna, pixel6Screen)!!
        assertEquals("in the middle", 540f, x, 15f)
        assertEquals("a third of the way down", 2400f / 3, y, 60f)
    }

    @Test
    fun anAntennaOffTheScreenGivesNoMark() {
        assertNull(AntennaMark.onScreen(Antenna.Declared(36, 2, 72, 157), pixel6Screen))
        assertNull(AntennaMark.onScreen(pixel6Antenna, ScreenGeometry(1080, 2400, 0f, 0f)))
    }

    /** Off the screen, the antenna still has a place, above it here; none when the screen's size is unknown. */
    @Test
    fun anAntennaOffTheScreenStillHasItsPlace() {
        val (x, y) = AntennaMark.position(Antenna.Declared(36, 2, 72, 157), pixel6Screen)!!
        assertEquals("in the middle", 540f, x, 15f)
        assertEquals("above the screen", -(157f - 2400f / 411f * 25.4f) / 2 + 2f, y / 411f * 25.4f, 0.1f)
        assertNull(AntennaMark.position(pixel6Antenna, ScreenGeometry(1080, 2400, 0f, 0f)))
    }

    @Test
    fun leIsReadFromTheCommandsStructure() {
        assertEquals(16, Apdu.expectedLength(Hex.parse("00 B0 00 00 10")))
        assertEquals(256, Apdu.expectedLength(Hex.parse("00 B0 00 00 00")))
        assertEquals(16_384, Apdu.expectedLength(Hex.parse("00 B0 00 00 00 40 00")))
        assertEquals(256, Apdu.expectedLength(Hex.parse("00 A4 04 00 06 F0 41 50 44 55 01 00")))
        assertNull(Apdu.expectedLength(Hex.parse("00 20 00 01 04 31 32 33 34")))
        assertNull(Apdu.expectedLength(Hex.parse("00 A4 04 00")))
        assertEquals(65_536, Apdu.expectedLength(Hex.parse("00 B0 00 00 00 00 00")))
    }

    @Test
    fun theStacksMakerOnlyFromItsOwnFiles() {
        assertEquals("ST", PhoneInfo.stackFromFileNames(listOf("libnfc-hal-st.conf", "libnfc-nci.conf"))?.maker)
        assertEquals("NXP", PhoneInfo.stackFromFileNames(listOf("libnfc-nxp.conf"))?.maker)
        assertNull("Android's own file names no maker", PhoneInfo.stackFromFileNames(listOf("libnfc-brcm.conf", "libnfc-nci.conf")))
    }
}
