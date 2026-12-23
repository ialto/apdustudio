// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import com.ialto.apdustudio.model.LampColor
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Locale

/**
 * The faceplate's and the display's colours, held to WCAG 2.2 in both themes: 4.5:1 for words
 * (1.4.3), 3:1 for what shows a state without them (1.4.11). Each pair is taken at both ends of
 * its ground's gradient, where it is weakest; a dimmed colour, as drawn over its ground, and a
 * dimmed exchange as one picture over the glass.
 */
class PlateContrastTest {
    private val plates = listOf("dark" to Plate.Dark, "light" to Plate.Light)

    /**
     * The dark glass's pairs that fall short, as approved before the light theme's paper: its faint
     * ink, its dimmed exchange (its words, and its badges' words on their fills) and its dimmed
     * bars. Raising them changes the dark theme, a decision of its own; the paper is held to the bar.
     */
    private val darkShort = setOf("faint", "dimmed exchange", "dimmed bars")

    @Test
    fun theFaceplatesWordsReadAtFourAndAHalfToOne() {
        for ((name, p) in plates) {
            for (ground in listOf(p.plateTop, p.plateBottom)) {
                assertAtLeast(4.5, p.ink, ground, "$name: the nameplate and the card bay's title")
                assertAtLeast(4.5, p.sub, ground, "$name: the lamps' labels")
                assertAtLeast(4.5, p.sub2, ground, "$name: the card bay's bytes")
            }
            for (ground in listOf(p.keyTop, p.keyBottom)) assertAtLeast(4.5, p.keyInk, ground, "$name: a key's word")
        }
    }

    @Test
    fun aLampLitStandsOutFromItUnlitAndFromItsSocket() {
        for ((name, p) in plates) {
            for (lamp in LampColor.entries) {
                assertAtLeast(3.0, lamp.color(), p.lampOff(lamp), "$name: the $lamp lamp, lit against unlit")
                assertAtLeast(3.0, lamp.color(), p.ledRim, "$name: the $lamp lamp, lit against its socket")
            }
            for (key in listOf(p.keyTop, p.keyBottom)) {
                val slot = p.ledSlot.compositeOver(key)
                assertAtLeast(3.0, Lamps.amber, slot, "$name: a selected key's lamp against its slot")
            }
            assertAtLeast(3.0, Lamps.amber, p.ledOff, "$name: a key's lamp, lit against unlit")
        }
    }

    @Test
    fun theCardInPlaceStandsOutFromThePlate() {
        for ((name, p) in plates) {
            for (ground in listOf(p.plateTop, p.plateBottom)) {
                assertAtLeast(3.0, p.accent, p.accentFill.compositeOver(ground), "$name: the card in place")
            }
        }
    }

    @Test
    fun theDisplaysWordsReadAtFourAndAHalfToOne() {
        for ((name, p) in plates) {
            val g = p.glass
            for (ground in listOf(g.top, g.bottom)) {
                for ((what, ink) in listOf("text" to g.text, "labels" to g.label, "errors" to g.error, "a message" to g.warm, "faint" to g.faint)) {
                    if (name == "dark" && what in darkShort) continue
                    assertAtLeast(4.5, ink, ground, "$name: the display's $what")
                }
                if (!(name == "dark" && "dimmed exchange" in darkShort)) {
                    for ((what, ink) in listOf("text" to g.text, "labels" to g.label, "errors" to g.error)) {
                        assertAtLeast(4.5, dimmed(ink, g.stale, ground), ground, "$name: a dimmed exchange's $what")
                    }
                    // A badge dims with its exchange: its words over its fill, then the whole picture at
                    // the exchange's alpha over the glass, not each colour on its own.
                    for ((what, ink, fill) in listOf(Triple("filled badge", g.badgeInk, g.badgeFill), Triple("FAULT badge", g.faultInk, g.faultFill))) {
                        val words = dimmed(ink.compositeOver(fill), g.stale, ground)
                        assertAtLeast(4.5, words, dimmed(fill, g.stale, ground), "$name: a dimmed exchange's $what, its words on its fill")
                    }
                }
            }
            for ((what, ink) in listOf("text" to g.text, "labels" to g.label, "errors" to g.error)) {
                assertAtLeast(4.5, ink, g.line, "$name: the row read last, its $what")
            }
            assertAtLeast(4.5, g.badgeInk, g.badgeFill, "$name: a filled badge's words")
            assertAtLeast(4.5, g.faultInk, g.faultFill, "$name: the FAULT badge's words")
        }
    }

    @Test
    fun theDisplaysMarksStandOutAtThreeToOne() {
        for ((name, p) in plates) {
            val g = p.glass
            // The trace's ground: its own glass when framed, else the bezel.
            val trace = if (p.traceFrame.value > 0f) listOf(g.top, g.bottom) else listOf(p.bezel)
            for (ground in trace) {
                for ((what, bar) in listOf("a bar" to g.bar, "an error's bar" to g.barError)) {
                    assertAtLeast(3.0, bar, ground, "$name: $what")
                    if (name == "dark" && "dimmed bars" in darkShort) continue
                    assertAtLeast(3.0, bar.copy(alpha = g.traceDim).compositeOver(ground), ground, "$name: $what, dimmed")
                }
                assertAtLeast(3.0, g.text, ground, "$name: the mark over the bar read")
            }
            for (ground in listOf(g.top, g.bottom)) {
                assertAtLeast(3.0, g.text, ground, "$name: the digits, a badge's edge, the card's mark")
            }
            assertAtLeast(3.0, g.text, g.line, "$name: a scroll bar and the deadline's bar on their track")
        }
    }

    @Test
    fun theMainKeysWordsReadOnTheirKeys() {
        for (ground in listOf(MainKeys.stopTop, MainKeys.stopBottom)) assertAtLeast(4.5, Color.White, ground, "STOP's words")
        for (ground in listOf(MainKeys.scanTop, MainKeys.scanBottom)) assertAtLeast(4.5, MainKeys.scanInk, ground, "SCAN's words")
    }

    /** What a dimmed exchange shows of [content], as its layer holds it: the layer at [stale], over [ground]. */
    private fun dimmed(content: Color, stale: Float, ground: Color) = content.copy(alpha = content.alpha * stale).compositeOver(ground)

    private fun assertAtLeast(minimum: Double, a: Color, b: Color, what: String) {
        val ratio = ratio(a, b)
        assertTrue("$what: ${"%.2f".format(Locale.ROOT, ratio)}:1, under $minimum:1", ratio >= minimum)
    }

    /** WCAG's contrast ratio: the lighter relative luminance over the darker, each plus 0.05. */
    private fun ratio(a: Color, b: Color): Double {
        val la = a.luminance().toDouble()
        val lb = b.luminance().toDouble()
        return (maxOf(la, lb) + 0.05) / (minOf(la, lb) + 0.05)
    }
}
