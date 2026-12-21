// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.lang.reflect.Modifier
import java.util.Locale

/**
 * The dark plate is the approved look: a change to the light plate leaves it as it is, and a
 * value of its own changes only by a decision, here and in [Plate.Dark] together.
 */
class DarkPlateTest {
    /** The dark plate as approved, its display's amber glass with it; the tokens added for the light theme at what it drew before them. */
    private val approved = Plate(
        dark = true,
        plateTop = Color(0xFF172033), plateBottom = Color(0xFF0B1220),
        ink = Color(0xFFE2E8F0), sub = Color(0xFF94A3B8), sub2 = Color(0xFFCBD5E1),
        keyTop = Color(0xFF27354D), keyBottom = Color(0xFF18212F), keyBorder = Color(0xFF334155),
        keyInk = Color(0xFFE2E8F0), keyShadow = Color(0xFF05080F),
        ledOff = Color(0xFF1E293B), ledSlot = Color.Transparent, ledRim = Color(0xFF0B1220),
        lampOffGreen = Color(0xFF1E293B), lampOffAmber = Color(0xFF1E293B), lampOffRed = Color(0xFF1E293B),
        glow = 1f,
        accent = Color(0xFFF59E0B), accentFill = Color.Transparent, accentGlow = 1f,
        bezel = Color(0xFF04060B), windowShade = 0.8f, chamfer = Color.Transparent,
        traceFrame = 0.dp,
        glass = GlassColors(
            top = Color(0xFF191207), bottom = Color(0xFF0A0804),
            text = Color(0xFFF59E0B), label = Color(0xFFC98A2E), error = Color(0xFFF87171),
            warm = Color(0xFFF2C46D), faint = Color(0xFF8A6420),
            line = Color(0xFF2A1C06), lineStrong = Color(0xFF4A3410),
            glow = 1f, shade = Color.Transparent, edge = Color.Transparent,
            badgeInk = Color(0xFF1C1203), badgeFill = Color(0xFFF59E0B),
            faultInk = Color(0xFF1C1203), faultFill = Color(0xFFEF4444),
            bar = Color(0xFFF59E0B), barError = Color(0xFFEF4444),
            stale = 0.45f, traceDim = 0.35f,
        ),
        groove = Color(0x12FFFFFF),
        screwLight = Color(0xFF64748B), screwDark = Color(0xFF1E293B),
    )

    @Test
    fun theDarkPlateKeepsItsApprovedValues() {
        val changed = changes(approved, Plate.Dark) + changes(approved.glass, Plate.Dark.glass).map { "glass.$it" }
        assertTrue(
            "The dark plate is the approved look; change it by a decision, here and in Theme.kt together: " +
                changed.joinToString(),
            changed.isEmpty(),
        )
        assertEquals(approved, Plate.Dark)
    }

    /** The fields of [b] that differ from [a]'s, each with both values; the display's glass is compared on its own. */
    private fun <T : Any> changes(a: T, b: T): List<String> = a.javaClass.declaredFields
        .filterNot { Modifier.isStatic(it.modifiers) }
        .onEach { it.isAccessible = true }
        .filter { it.get(a) != it.get(b) && it.type != GlassColors::class.java }
        .map { "${it.name} ${shown(it.get(a))} → ${shown(it.get(b))}" }

    /** A value as the test tells it: a colour, which a field keeps packed in a Long, as #AARRGGBB. */
    private fun shown(value: Any?): String =
        if (value is Long) "#%08X".format(Locale.ROOT, Color(value.toULong()).toArgb()) else value.toString()
}
