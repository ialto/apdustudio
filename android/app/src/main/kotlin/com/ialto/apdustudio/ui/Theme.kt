// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.R

/**
 * The faceplate's colours, dark slate or light aluminium, as [ThemeChoice] sets them. The light
 * plate is a warm aluminium, in the hues of the display's amber, with its lamps in dark sockets and
 * its windows framed in dark umber, as an instrument's by daylight: a glow lights a dark plate but
 * smudges a light one. [glass] is its display's.
 */
@Immutable
data class Plate(
    val dark: Boolean,
    val plateTop: Color,
    val plateBottom: Color,
    val ink: Color,
    val sub: Color,
    val sub2: Color,
    val keyTop: Color,
    val keyBottom: Color,
    val keyBorder: Color,
    val keyInk: Color,
    val keyShadow: Color,
    /** A key's lamp, unlit. */
    val ledOff: Color,
    /** The slot a key's lamp sits in; transparent, none. */
    val ledSlot: Color,
    /** A lamp's socket. */
    val ledRim: Color,
    /** A lamp's lens, unlit: a dark glass of its colour. */
    val lampOffGreen: Color,
    val lampOffAmber: Color,
    val lampOffRed: Color,
    /** How strongly what is lit glows over the plate, 1 at full. */
    val glow: Float,
    /** The card in place: its outline, what fills it, and how strongly it glows. */
    val accent: Color,
    val accentFill: Color,
    val accentGlow: Float,
    /** The frame of the display's and the trace's windows. */
    val bezel: Color,
    /** How dark the shade at the top of a window is. */
    val windowShade: Float,
    /** The light edge under a window, as on a machined plate; transparent, none. */
    val chamfer: Color,
    /** How much of the bezel shows around the trace's own glass, the display's; none, and the bezel is its glass. */
    val traceFrame: Dp,
    val glass: GlassColors,
    val groove: Color,
    val screwLight: Color,
    val screwDark: Color,
) {
    companion object {
        val Dark = Plate(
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
            traceFrame = 0.dp, glass = GlassColors.Amber,
            groove = Color(0x12FFFFFF),
            screwLight = Color(0xFF64748B), screwDark = Color(0xFF1E293B),
        )
        val Light = Plate(
            dark = false,
            plateTop = Color(0xFFEDEAE3), plateBottom = Color(0xFFD3CDC1),
            ink = Color(0xFF211C14), sub = Color(0xFF574F42), sub2 = Color(0xFF3B3429),
            keyTop = Color(0xFFFBF9F4), keyBottom = Color(0xFFE4DFD5), keyBorder = Color(0xFFA59D8E),
            keyInk = Color(0xFF211C14), keyShadow = Color(0xFF938B7C),
            ledOff = Color(0xFF605849), ledSlot = Color(0xFF2B2620), ledRim = Color(0xFF2B2620),
            lampOffGreen = Color(0xFF303B35), lampOffAmber = Color(0xFF443725), lampOffRed = Color(0xFF442C28),
            glow = 0.45f,
            accent = Color(0xFF9C4708), accentFill = Color(0x29F59E0B), accentGlow = 0.2f,
            bezel = Color(0xFF2B251D), windowShade = 0.28f, chamfer = Color(0xBFFFFFFF),
            traceFrame = 4.dp, glass = GlassColors.Paper,
            groove = Color(0x29211C14),
            screwLight = Color(0xFFFFFFFF), screwDark = Color(0xFF928A7B),
        )
    }
}

/**
 * The display's colours. By night, amber light on dark glass, as a fluorescent display; by day the
 * same hues with their lightness turned over, umber ink and amber labels on cream paper, as a
 * reflective display reads in daylight. Nothing glows on paper.
 */
@Immutable
data class GlassColors(
    val top: Color,
    val bottom: Color,
    val text: Color,
    val label: Color,
    val error: Color,
    /** A message's text. */
    val warm: Color,
    /** What is no data: the bytes' offsets, the trace's scale. */
    val faint: Color,
    val line: Color,
    val lineStrong: Color,
    /** How strongly what is lit glows on the glass, 1 at full. */
    val glow: Float,
    /** The shade the bezel casts at the glass's top, and the glass's edge; transparent, none. */
    val shade: Color,
    val edge: Color,
    /** A filled badge, and the FAULT badge: their words and their fill. */
    val badgeInk: Color,
    val badgeFill: Color,
    val faultInk: Color,
    val faultFill: Color,
    /** The trace's bars, and those that ended in an error. */
    val bar: Color,
    val barError: Color,
    /** How much of an exchange shows once its card is gone, and of the trace's bars when dimmed. */
    val stale: Float,
    val traceDim: Float,
) {
    companion object {
        val Amber = GlassColors(
            top = Color(0xFF191207), bottom = Color(0xFF0A0804),
            text = Color(0xFFF59E0B), label = Color(0xFFC98A2E), error = Color(0xFFF87171),
            warm = Color(0xFFF2C46D), faint = Color(0xFF8A6420),
            line = Color(0xFF2A1C06), lineStrong = Color(0xFF4A3410),
            glow = 1f, shade = Color.Transparent, edge = Color.Transparent,
            badgeInk = Color(0xFF1C1203), badgeFill = Color(0xFFF59E0B),
            faultInk = Color(0xFF1C1203), faultFill = Color(0xFFEF4444),
            bar = Color(0xFFF59E0B), barError = Color(0xFFEF4444),
            stale = 0.45f, traceDim = 0.35f,
        )
        val Paper = GlassColors(
            top = Color(0xFFFBF5E8), bottom = Color(0xFFF0E5CD),
            text = Color(0xFF2A1A06), label = Color(0xFF7A4609), error = Color(0xFFA3190F),
            warm = Color(0xFF38260A), faint = Color(0xFF7A5424),
            line = Color(0xFFE2D2AE), lineStrong = Color(0xFFC7AD78),
            glow = 0f, shade = Color(0x38000000), edge = Color(0x14000000),
            badgeInk = Color(0xFF2A1A06), badgeFill = Color(0xFFF59E0B),
            faultInk = Color(0xFFFFFFFF), faultFill = Color(0xFFB42318),
            bar = Color(0xFF3A2809), barError = Color(0xFFC0261A),
            stale = 0.86f, traceDim = 0.7f,
        )
    }
}

/** The display's colours in the theme's light, read where the faceplate is drawn, as [Plate.glass] gives them. */
object Glass {
    val top: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.top
    val bottom: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.bottom
    val text: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.text
    val label: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.label
    val error: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.error
    val warm: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.warm
    val faint: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.faint
    val line: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.line
    val lineStrong: Color @Composable @ReadOnlyComposable get() = LocalPlate.current.glass.lineStrong
}

object Lamps {
    val green = Color(0xFF22C55E)
    val amber = Color(0xFFF59E0B)
    val red = Color(0xFFEF4444)
}

object MainKeys {
    val stopTop = Color(0xFFDC2626)
    val stopBottom = Color(0xFF9B1C1C)
    val stopBorder = Color(0xFF7F1D1D)
    val stopShadow = Color(0xFF5B1212)
    val scanTop = Color(0xFFFBBF24)
    val scanBottom = Color(0xFFD97706)
    val scanBorder = Color(0xFFB45309)
    val scanShadow = Color(0xFF7C4A03)
    val scanInk = Color(0xFF1C1203)
}

/** Ubuntu for text, Ubuntu Condensed for the faceplate's labels, Ubuntu Mono for the display. */
object Fonts {
    val ubuntu = FontFamily(
        Font(R.font.ubuntu_regular, FontWeight.Normal),
        Font(R.font.ubuntu_medium, FontWeight.Medium),
        Font(R.font.ubuntu_bold, FontWeight.Bold),
    )
    val condensed = FontFamily(Font(R.font.ubuntu_condensed_regular, FontWeight.Normal))
    val mono = FontFamily(
        Font(R.font.ubuntu_mono_regular, FontWeight.Normal),
        Font(R.font.ubuntu_mono_bold, FontWeight.Bold),
    )
}

/**
 * The display's character grid: one size of Ubuntu Mono for all its small text, a line every
 * 20 points, and the large text twice that size.
 */
object Grid {
    val line = 20.sp
    private val base = TextStyle(
        fontFamily = Fonts.mono,
        fontSize = 12.5.sp,
        lineHeight = 20.sp,
        letterSpacing = 0.04.em,
        platformStyle = PlatformTextStyle(includeFontPadding = false),
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    )

    /** The small text, in the display's ink. */
    val small: TextStyle @Composable @ReadOnlyComposable get() = base.copy(color = Glass.text)
    val large: TextStyle @Composable @ReadOnlyComposable get() = small.copy(fontSize = 25.sp, lineHeight = 40.sp, fontWeight = FontWeight.Bold)
}

/** Whether the system asks for less motion: lamps don't fade, marks don't breathe. */
val LocalReducedMotion = staticCompositionLocalOf { false }

val LocalPlate = compositionLocalOf { Plate.Dark }

/**
 * The theme chosen in Settings: the system's, or light or dark whatever the system's. [stored]
 * is the value kept between runs; [label], the word on its key.
 */
enum class ThemeChoice(val stored: String, val label: String) {
    SYSTEM("system", "SYSTEM"),
    LIGHT("light", "LIGHT"),
    DARK("dark", "DARK"),
    ;

    /** Whether the plate is dark, [systemDark] saying whether the system's theme is. */
    fun dark(systemDark: Boolean): Boolean = when (this) {
        SYSTEM -> systemDark
        LIGHT -> false
        DARK -> true
    }

    companion object {
        /** The choice kept as [stored]; the system's when none was kept, or a value of no version. */
        fun of(stored: String?): ThemeChoice = entries.firstOrNull { it.stored == stored } ?: SYSTEM
    }
}
