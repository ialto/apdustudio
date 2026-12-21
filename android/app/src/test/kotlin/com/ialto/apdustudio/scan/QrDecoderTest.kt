// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.scan

import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.ialto.apdustudio.link.PairingCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.random.Random

/** The scanner's decoder on frames made as a camera gives them: a code within a larger, padded frame. */
class QrDecoderTest {
    private val width = 1280
    private val height = 720
    private val stride = 1344

    /** A grey frame of [width] × [height] in rows of [stride] bytes, with [text]'s QR code at ([x], [y]). */
    private fun frame(text: String?, x: Int = 400, y: Int = 80, size: Int = 560, noise: Int = 0): ByteArray {
        val random = Random(7)
        val bytes = ByteArray(stride * height) { (150 + if (noise > 0) random.nextInt(-noise, noise) else 0).toByte() }
        if (text != null) {
            val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size)
            for (row in 0 until size) for (col in 0 until size) {
                val dark = matrix[col, row]
                val shade = if (dark) 30 else 225
                bytes[(y + row) * stride + x + col] = (shade + if (noise > 0) random.nextInt(-noise, noise) else 0).toByte()
            }
        }
        return bytes
    }

    @Test
    fun aPairingCodeInAFrameIsRead() {
        val text = QrDecoder.decode(frame(CODE), width, height, stride)
        assertEquals(CODE, text)
        assertTrue(PairingCode.read(text!!) is PairingCode.Read.Ok)
    }

    @Test
    fun aNoisyFrameStillReads() {
        assertEquals(CODE, QrDecoder.decode(frame(CODE, x = 600, y = 120, size = 480, noise = 25), width, height, stride))
    }

    @Test
    fun aFrameWithoutACodeGivesNothing() {
        assertNull(QrDecoder.decode(frame(null, noise = 40), width, height, stride))
    }

    private companion object {
        const val CODE = "APDUSTUDIO-PAIR:1:7816:3C7A19E2058B41D60F9327AE5C18F46B:90D4B36DAAF379104E31811387A31D458992A63772E962F9509580E7635018CC:192.168.1.20+10.0.0.5"
    }
}
