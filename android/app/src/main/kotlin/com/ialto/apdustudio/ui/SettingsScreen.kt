// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.BuildConfig
import com.ialto.apdustudio.feedback.FeedbackSettings
import com.ialto.apdustudio.link.Versions

/** What About says. */
data class About(val appVersion: String, val linkVersion: String?) {
    companion object {
        /** This build's: its version, and the link's versions it speaks. */
        fun ofThisApp() = About(BuildConfig.VERSION_NAME, Versions.SPOKEN.joinToString(", "))
    }
}

/**
 * Settings: Sound and Vibration, each on or off; the theme, the system's or one of the two;
 * About, with the licences. No setting for time outs or presence checks: ApduStudio sets each command's
 * time out, and changing the presence checks would activate the card again.
 */
@Composable
fun SettingsScreen(
    settings: FeedbackSettings,
    about: About,
    onChange: (FeedbackSettings) -> Unit,
    onLicences: () -> Unit,
    onBack: () -> Unit,
    onTouch: () -> Unit = {},
    theme: ThemeChoice = ThemeChoice.SYSTEM,
    onTheme: (ThemeChoice) -> Unit = {},
) {
    PlatePage("SETTINGS", onBack, onTouch) {
        Section("FEEDBACK")
        Toggle(
            "SOUND",
            "A soft tone when a card comes, two when it is lost; none for each command. The phone’s silent and vibrate modes mute it.",
            settings.sound,
        ) { onTouch(); onChange(settings.copy(sound = it)) }
        Toggle(
            "VIBRATION",
            "For your touches, and once when a card comes, twice when it is lost, while the phone is in your hand. Lying still on the card, the tone stands in.",
            settings.vibration,
        ) { onTouch(); onChange(settings.copy(vibration = it)) }
        Section("WHAT STAYS ON THE PHONE")
        Note(
            "The app keeps the exchanges in memory only, and writes none to Android’s log. " +
                "Android may keep its own log of NFC traffic, which goes into bug reports; some phones do. " +
                "The recent apps screen shows the faceplate as you left it.",
        )
        Section("THEME")
        Row(Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 4.dp).selectableGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (choice in ThemeChoice.entries) {
                LedKey(choice.label, choice == theme, Role.RadioButton, Modifier.weight(1f)) {
                    onTouch()
                    onTheme(choice)
                }
            }
        }
        Note("SYSTEM follows the phone’s theme; LIGHT and DARK keep theirs whatever the phone’s. Dark slate, or light aluminium: the display keeps its amber.")
        Section("ABOUT")
        Value("APDUSTUDIO FOR ANDROID", about.appVersion)
        Value("LINK VERSION", about.linkVersion ?: "NOT IN THIS VERSION")
        Value("MADE BY", "IALTO")
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp)
                .clickable(role = Role.Button, onClickLabel = "Show the licences") { onTouch(); onLicences() },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText("LICENCES", Modifier.weight(1f), style = labelStyle())
            BasicText("SHOW ›", style = valueStyle())
        }
        Note("Apache License 2.0. The fonts: Ubuntu Font Licence 1.0. Nothing leaves the phone but to the PC you link.")
    }
}

/** The licences shipped with the app, as plain text. */
@Composable
fun LicencesScreen(texts: List<Pair<String, String>>, onBack: () -> Unit, onTouch: () -> Unit = {}) {
    PlatePage("LICENCES", onBack, onTouch) {
        for ((title, text) in texts) {
            Section(title)
            BasicText(text, style = TextStyle(fontFamily = Fonts.mono, fontSize = 11.sp, lineHeight = 15.sp, color = LocalPlate.current.sub2))
        }
    }
}

/** A page of the plate: a back key, a title, and [content], which scrolls. */
@Composable
internal fun PlatePage(title: String, onBack: () -> Unit, onTouch: () -> Unit, content: @Composable () -> Unit) {
    val p = LocalPlate.current
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(p.plateTop, p.plateBottom)))) {
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
            Screw(Modifier.align(Alignment.TopStart).offset(7.dp, 7.dp))
            Screw(Modifier.align(Alignment.TopEnd).offset((-7).dp, 7.dp))
            Column(Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 18.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    SquareKey(
                        Modifier.clickable(role = Role.Button) { onTouch(); onBack() }.semantics { contentDescription = "Back" },
                    ) { PathIcon(listOf(IconPaths.back), p.ink) }
                    Spacer(Modifier.width(12.dp))
                    BasicText(
                        title,
                        Modifier.semantics { heading() },
                        style = TextStyle(fontFamily = Fonts.ubuntu, fontWeight = FontWeight.Medium, fontSize = 15.sp, letterSpacing = 0.2.em, color = p.ink),
                    )
                }
                Column(
                    Modifier.fillMaxWidth().weight(1f).padding(top = 8.dp).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) { content() }
            }
        }
    }
}

@Composable
private fun labelStyle() = TextStyle(fontFamily = Fonts.condensed, fontSize = 13.sp, letterSpacing = 0.16.em, color = LocalPlate.current.ink)

@Composable
private fun valueStyle() = TextStyle(fontFamily = Fonts.mono, fontSize = 13.sp, color = LocalPlate.current.sub2)

@Composable
private fun Section(title: String) {
    val p = LocalPlate.current
    BasicText(
        title,
        Modifier.padding(top = 18.dp, bottom = 2.dp).fillMaxWidth()
            .drawBehind { drawLine(p.groove, Offset(0f, size.height + 4.dp.toPx()), Offset(size.width, size.height + 4.dp.toPx()), 1.dp.toPx()) }
            .semantics { heading() },
        style = TextStyle(fontFamily = Fonts.condensed, fontSize = 11.sp, letterSpacing = 0.22.em, color = p.sub),
    )
}

@Composable
private fun Note(text: String) {
    BasicText(text, style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 13.sp, lineHeight = 19.sp, color = LocalPlate.current.sub))
}

@Composable
private fun Value(key: String, value: String) {
    Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
        BasicText(key, Modifier.weight(1f), style = labelStyle())
        BasicText(value, style = valueStyle())
    }
}

/** A switch drawn as an instrument's: a slot, a knob, and ON or OFF in words. */
@Composable
private fun Toggle(title: String, text: String, on: Boolean, onChange: (Boolean) -> Unit) {
    val p = LocalPlate.current
    Row(
        // Apart from the next setting, the switch by the title it sets.
        Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(on, role = Role.Switch, onValueChange = onChange).padding(vertical = 7.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            BasicText(title, style = labelStyle())
            BasicText(text, style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 12.5.sp, lineHeight = 18.sp, color = p.sub))
        }
        Spacer(Modifier.width(14.dp))
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Box(
                Modifier.size(52.dp, 28.dp).clip(RoundedCornerShape(14.dp)).background(p.bezel)
                    .border(1.dp, p.keyBorder, RoundedCornerShape(14.dp)).padding(3.dp),
                contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
            ) {
                Box(
                    Modifier.size(22.dp)
                        .drawBehind { if (on) glow(Offset(size.width / 2, size.height / 2), 16.dp.toPx(), Lamps.amber, 0.7f * p.glow) }
                        .clip(RoundedCornerShape(11.dp))
                        .background(if (on) Brush.verticalGradient(listOf(MainKeys.scanTop, MainKeys.scanBottom)) else Brush.verticalGradient(listOf(p.keyTop, p.keyBottom))),
                )
            }
            BasicText(if (on) "ON" else "OFF", style = TextStyle(fontFamily = Fonts.condensed, fontSize = 10.5.sp, letterSpacing = 0.18.em, color = p.sub))
        }
    }
}
