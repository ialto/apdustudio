// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.view.HapticFeedbackConstants
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalView
import com.ialto.apdustudio.feedback.FeedbackPolicy
import com.ialto.apdustudio.feedback.FeedbackSettings
import com.ialto.apdustudio.model.LinkState
import com.ialto.apdustudio.model.MainAction
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.ReaderFeed
import com.ialto.apdustudio.model.Review
import com.ialto.apdustudio.model.View
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow

private enum class Page { FACEPLATE, SETTINGS, LICENCES, PRIVACY, SCANNER }

/**
 * The app's pages: the faceplate, Settings, the licences, the privacy policy, and the scanner
 * where there is a [scanner] (the demo has none: SCAN moves its scenes on). Their plate is dark or
 * light as [theme] says.
 */
@Composable
fun ReaderApp(
    feed: ReaderFeed,
    settings: StateFlow<FeedbackSettings>,
    onSettings: (FeedbackSettings) -> Unit,
    about: About,
    licences: () -> List<Pair<String, String>>,
    onNfcSettings: () -> Unit,
    onAppSettings: () -> Unit = {},
    scanner: Scanner? = null,
    theme: ThemeChoice = ThemeChoice.SYSTEM,
    onTheme: (ThemeChoice) -> Unit = {},
    privacy: () -> String = { "" },
) {
    val dark = theme.dark(isSystemInDarkTheme())
    val feedback by settings.collectAsState()
    val view = LocalView.current
    val touch = {
        if (FeedbackPolicy.touch(feedback)) view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
    }
    CompositionLocalProvider(LocalPlate provides if (dark) Plate.Dark else Plate.Light) {
        var page by rememberSaveable { mutableStateOf(Page.FACEPLATE) }
        when (page) {
            Page.FACEPLATE -> LiveFaceplate(
                feed,
                FaceplateActions(
                    onMain = { action ->
                        when (action) {
                            MainAction.STOP -> feed.stop()
                            MainAction.LINK -> feed.link()
                            MainAction.PAIR -> feed.pair()
                            MainAction.SCAN -> scanner?.prepare { page = Page.SCANNER } ?: feed.scan()
                            MainAction.FORGET -> feed.forget()
                            MainAction.NFC_SETTINGS -> onNfcSettings()
                            MainAction.APP_SETTINGS -> onAppSettings()
                            MainAction.NONE -> Unit
                        }
                    },
                    onSettings = { page = Page.SETTINGS },
                    onTouch = touch,
                ),
            )
            Page.SETTINGS -> {
                BackHandler { page = Page.FACEPLATE }
                SettingsScreen(feedback, about, onSettings, { page = Page.LICENCES }, { page = Page.FACEPLATE }, touch, theme, onTheme, onPrivacy = { page = Page.PRIVACY })
            }
            Page.LICENCES -> {
                BackHandler { page = Page.SETTINGS }
                val texts = remember { licences() }
                LicencesScreen(texts, { page = Page.SETTINGS }, touch)
            }
            Page.PRIVACY -> {
                BackHandler { page = Page.SETTINGS }
                val policy = remember { privacy() }
                PrivacyScreen(policy, { page = Page.SETTINGS }, touch)
            }
            Page.SCANNER -> {
                BackHandler { page = Page.FACEPLATE }
                if (scanner != null) ScannerScreen(
                    preview = { modifier ->
                        scanner.Preview(
                            modifier,
                            onCode = { text ->
                                page = Page.FACEPLATE
                                feed.scanned(text)
                            },
                            onError = {
                                page = Page.FACEPLATE
                                feed.noCamera(refused = false)
                            },
                        )
                    },
                    onCancel = { page = Page.FACEPLATE },
                    onTouch = touch,
                )
            }
        }
    }
}

/**
 * The faceplate, redrawn when the model changes or when something on it changes by itself (a
 * lamp's flash ends, the trace moves): no animation runs while nothing changes.
 */
@Composable
fun LiveFaceplate(feed: ReaderFeed, actions: FaceplateActions) {
    val model by feed.model.collectAsState()
    var tick by remember { mutableIntStateOf(0) }
    val now = remember(model, tick) { feed.now() }
    val mode = when (model.link) {
        is LinkState.Linked -> 0
        is LinkState.Pairing -> 1
        is LinkState.None -> 2
        is LinkState.Linking -> 3
    }
    // The view the person chose, kept while cards come and go and when Android makes the activity
    // again. Another state of the link takes it back; so does news the phone tells, which shows
    // first (Panel.defaultView), but not that news going away.
    // A view chosen with a key that changes the link's state (LIVE, leaving pairing) is kept
    // through that change: [carried] holds it, with the state it was chosen in.
    var carried by remember { mutableStateOf<Pair<Int, View>?>(null) }
    var chosen by rememberSaveable(mode) { mutableStateOf(carried?.takeIf { it.first != mode }?.second) }
    LaunchedEffect(mode) { if (carried?.first != mode) carried = null }
    // The notice seen last: news is another one. Composition only reads; the effect writes.
    var seen by remember { mutableStateOf(model.notice) }
    val news = model.notice != null && model.notice != seen
    LaunchedEffect(model.notice) {
        if (news) chosen = null
        seen = model.notice
    }
    val view = if (news) null else chosen
    // The exchanges held for reading in LOG: in memory only, never in the saved state, and gone
    // with the link. LOG opened anew (Android made the activity again) holds what the link keeps.
    var review by remember(mode) { mutableStateOf<Review?>(null) }
    LaunchedEffect(view) { review = if (view == View.LOG) review ?: Review(feed.model.value.exchanges) else null }
    val reading = review.takeIf { view == View.LOG }
    val plate = remember(model, view, now, reading) { Panel.describe(model, view, now, reading) }
    LaunchedEffect(plate.nextChangeMs) {
        val next = plate.nextChangeMs ?: return@LaunchedEffect
        delay((next - feed.now()).coerceAtLeast(1))
        tick++
    }
    BackHandler(model.link is LinkState.Pairing) { feed.leavePairing() }
    // Back from an exchange read goes to the list it came from.
    BackHandler(reading?.open != null) { review = reading?.close() }
    KeepScreenOn(plate.keepScreenOn)
    FaceplateScreen(
        plate,
        FaceplateActions(
            // PCS, without a link, opens pairing.
            onKey = {
                when {
                    it == View.PCS && model.link !is LinkState.Pairing -> feed.pair()
                    // LIVE, while pairing, leaves it, as Back does, and a PC chosen to forget with it.
                    it == View.LIVE && model.link is LinkState.Pairing -> {
                        carried = mode to it
                        feed.leavePairing(all = true)
                        chosen = it
                    }
                    // LOG holds what the link keeps now, again when it is pressed again.
                    it == View.LOG -> {
                        review = Review(feed.model.value.exchanges)
                        chosen = it
                    }
                    else -> chosen = it
                }
            },
            onMain = actions.onMain,
            onSettings = actions.onSettings,
            onTouch = actions.onTouch,
            onForget = feed::askForget,
            // From LIVE, what the link keeps now is held; from LOG, the list already held.
            onOpen = { key ->
                review = (reading ?: Review(feed.model.value.exchanges)).opening(key)
                chosen = View.LOG
            },
            onStep = { by -> review = reading?.step(by) },
        ),
    )
}

/** The screen stays on while a PC is linked. */
@Composable
private fun KeepScreenOn(on: Boolean) {
    val view = LocalView.current
    DisposableEffect(on) {
        view.keepScreenOn = on
        onDispose { view.keepScreenOn = false }
    }
}
