// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.content.Context
import android.graphics.Color
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.ialto.apdustudio.feedback.FeedbackSettings
import com.ialto.apdustudio.link.Told
import com.ialto.apdustudio.link.Versions
import com.ialto.apdustudio.model.Demo
import com.ialto.apdustudio.model.LinkFeed
import com.ialto.apdustudio.model.LinkState
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.ReaderFeed
import com.ialto.apdustudio.model.ReaderModel
import com.ialto.apdustudio.model.Review
import com.ialto.apdustudio.model.Scene
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.model.View
import com.ialto.apdustudio.nfc.CardState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * The screens drawn on the JVM, in both themes, at the Pixel 6's size: Robolectric draws them
 * with Android's own graphics (native graphics mode), Compose's test rule captures them. Each
 * capture is written to `build/screenshots` for a person to look at; the tests check what can be
 * checked in words: the texts, the descriptions TalkBack reads, the touch targets.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w411dp-h914dp-420dpi")
class ScreensTest {
    @get:Rule
    val compose = createComposeRule()

    /** The Pixel 6's screen as the window is drawn: 411 by 914 dp at 2.625 pixels each. */
    private val screen = ScreenGeometry(1079, 2399, 420f, 420f)

    private sealed interface Shot {
        data class Face(
            val scene: Scene,
            val view: View? = null,
            val fontScale: Float = 1f,
            val review: Review? = null,
            val at: Long? = null,
        ) : Shot
        data object Settings : Shot
        data object Privacy : Shot
        data object Scanner : Shot
    }

    private var shot by mutableStateOf<Shot>(Shot.Face(Scene.LIVE))
    private var dark by mutableStateOf(true)

    private fun show() {
        compose.setContent {
            CompositionLocalProvider(
                LocalPlate provides if (dark) Plate.Dark else Plate.Light,
                LocalReducedMotion provides true,
                LocalScreen provides screen,
            ) {
                when (val s = shot) {
                    is Shot.Face -> {
                        val density = LocalDensity.current
                        CompositionLocalProvider(LocalDensity provides Density(density.density, s.fontScale)) {
                            val at = s.at ?: Demo.stillAt(s.scene)
                            FaceplateScreen(Panel.describe(Demo.model(s.scene, at), s.view, at, s.review), FaceplateActions())
                        }
                    }
                    Shot.Settings -> SettingsScreen(FeedbackSettings(), about, {}, {}, {})
                    Shot.Privacy -> PrivacyScreen(policy, {})
                    // No camera on the JVM: the square stays dark, as before the first frame.
                    Shot.Scanner -> ScannerScreen(preview = {}, onCancel = {})
                }
            }
        }
    }

    private fun capture(name: String) {
        compose.waitForIdle()
        compose.onRoot().capturePng(File(screenshots, "$name-${if (dark) "dark" else "light"}.png"))
    }

    /** LOG held at the demo's still moment, read 2 exchanges later. */
    private val heldAt = Demo.stillAt(Scene.LIVE)
    private val later = Demo.START_MS + 4_700
    private val held = Review(Demo.model(Scene.LIVE, heldAt).exchanges)

    private fun opened(number: Int) = held.opening(held.held.first { it.number == number }.key)

    private val shots = listOf(
        "live" to Shot.Face(Scene.LIVE),
        "hold" to Shot.Face(Scene.HOLD),
        "lost" to Shot.Face(Scene.LOST),
        "lost-large-font" to Shot.Face(Scene.LOST, null, 1.5f),
        "place" to Shot.Face(Scene.PLACE),
        "card" to Shot.Face(Scene.LIVE, View.CARD),
        "nfc-v" to Shot.Face(Scene.NFC_V),
        "nfc-v-card" to Shot.Face(Scene.NFC_V, View.CARD),
        "memory-card" to Shot.Face(Scene.MEMORY, View.CARD),
        "unfit-card" to Shot.Face(Scene.UNFIT, View.CARD),
        "probe" to Shot.Face(Scene.PROBE),
        "first" to Shot.Face(Scene.FIRST),
        // Never paired, a card in place: what the phone does alone and where ApduStudio is.
        "ready" to Shot.Face(Scene.READY, View.LIVE),
        "ready-large-font" to Shot.Face(Scene.READY, View.LIVE, 1.5f),
        "pcs" to Shot.Face(Scene.PCS),
        "scanner" to Shot.Scanner,
        "pair" to Shot.Face(Scene.PAIR),
        "no-network" to Shot.Face(Scene.NO_NETWORK),
        "forget" to Shot.Face(Scene.FORGET),
        "linking" to Shot.Face(Scene.LINKING),
        "help" to Shot.Face(Scene.PAIR, View.HELP),
        "phone" to Shot.Face(Scene.LIVE, View.PHONE),
        "log" to Shot.Face(Scene.LIVE, View.LOG, review = held, at = later),
        "past" to Shot.Face(Scene.LIVE, View.LOG, review = opened(13), at = later),
        "past-long" to Shot.Face(Scene.LIVE, View.LOG, review = opened(14), at = later),
        "past-old" to Shot.Face(Scene.LIVE, View.LOG, review = opened(3), at = later),
        "past-large-font" to Shot.Face(Scene.LIVE, View.LOG, 1.5f, opened(14), later),
        "nfc-off" to Shot.Face(Scene.NFC_OFF),
        "large-font" to Shot.Face(Scene.LIVE, fontScale = 1.5f),
        "settings" to Shot.Settings,
        "privacy" to Shot.Privacy,
    )

    /** About as the app gives it, so that the shots show the link's version as the phone does. */
    private val about = About("0.1.0", Versions.SPOKEN.joinToString(", "))

    /** The privacy policy the build ships, docs/privacy.md, copied into its assets. */
    private val policy by lazy {
        ApplicationProvider.getApplicationContext<Context>().assets.open("docs/privacy.md").bufferedReader().use { it.readText() }
    }

    /** PRIVACY POLICY opens the policy: a button TalkBack names, as LICENCES is, 48 dp high. */
    @Test
    fun privacyOpensThePolicy() {
        var opened = 0
        compose.setContent { SettingsScreen(FeedbackSettings(), about, {}, {}, {}, onPrivacy = { opened++ }) }
        compose.onNode(hasText("PRIVACY POLICY") and hasClickAction()).performScrollTo()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
            .assert(SemanticsMatcher("named for TalkBack") { it.config.getOrNull(SemanticsActions.OnClick)?.label == "Show the privacy policy" })
            .assertHeightIsAtLeast(48.dp)
            .assert(SemanticsMatcher("SHOW left to the action's name") { it.config[SemanticsProperties.Text].map { t -> t.text } == listOf("PRIVACY POLICY") })
            .performClick()
        assertEquals(1, opened)
    }

    /** The policy keeps to the Markdown the page reads, so that an edit never shows raw Markdown on the phone. */
    @Test
    fun thePolicyKeepsToTheMarkdownThePageReads() {
        val stray = policy.lines().withIndex().filter { (n, raw) ->
            val line = raw.trim()
            "**" in line || "`" in line || "](" in line || "<" in line || line.startsWith(">") || line.startsWith("|") ||
                line.startsWith("###") || (line.startsWith("# ") && n > 0) || Regex("^([*+]|\\d+[.)])\\s").containsMatchIn(line)
        }
        assertTrue("docs/privacy.md, lines the page would show as Markdown: ${stray.map { it.index + 1 }}", stray.isEmpty())
    }

    /** The policy reads as Settings' notes: its headings, its paragraphs, its items, and no Markdown left. */
    @Test
    fun thePolicyIsSetAsText() {
        val blocks = PolicyBlock.of(policy)
        assertTrue(PolicyBlock.Heading("In short") in blocks)
        assertTrue(blocks.any { it is PolicyBlock.Item && it.text.startsWith("NFC: ") })
        assertTrue(blocks.none { "#" in it.text || "](" in it.text || "**" in it.text || it.text.startsWith("- ") || "'" in it.text })
        assertTrue(blocks.any { "’" in it.text })
        shot = Shot.Privacy
        show()
        compose.onNodeWithText("In short".uppercase()).assertIsDisplayed()
        compose.onNodeWithText("Questions:", substring = true).performScrollTo().assertIsDisplayed()
    }

    /** At twice the text size, the policy still scrolls to its end. */
    @Test
    fun thePolicyScrollsAtTwiceTheTextSize() {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) { PrivacyScreen(policy, {}) }
        }
        compose.onNodeWithText("Questions:", substring = true).performScrollTo().assertIsDisplayed()
    }

    /** The end of Settings, About and what it shows, scrolled into sight. */
    @Test
    fun drawsTheEndOfSettingsInBothThemes() {
        shot = Shot.Settings
        show()
        compose.onNodeWithText("LICENCES").performScrollTo()
        for (theme in listOf(true, false)) {
            dark = theme
            capture("settings-about")
        }
    }

    @Test
    fun drawsEachStateInBothThemes() {
        show()
        for (theme in listOf(true, false)) {
            dark = theme
            for ((name, s) in shots) {
                shot = s
                capture(name)
            }
        }
    }

    @Test
    fun liveReadsAloud() {
        show()
        compose.onNodeWithContentDescription("LINK on, DESKTOP-1").assertExists()
        compose.onNodeWithContentDescription("FAULT off, no fault").assertExists()
        compose.onNodeWithContentDescription("Last command: 11.2 milliseconds").assertExists()
        compose.onNodeWithContentDescription("Stop: closes the link with DESKTOP-1 at once").assertExists()
        compose.onNodeWithText("VERIFY").assertIsDisplayed()
        compose.onNodeWithText("LINKED · DESKTOP-1 · WI-FI").assertIsDisplayed()
        key("LIVE").assertIsSelected()
    }

    @Test
    fun largeFontShowsThePlainList() {
        shot = Shot.Face(Scene.LIVE, fontScale = 1.5f)
        show()
        compose.onNodeWithText("00 20 00 01 04 31 32 33 34", substring = true).assertExists()
        compose.onNodeWithText("VERIFIES A PIN", substring = true).assertExists()
    }

    /** On a screen shorter than the Pixel's, as a Poco X3 NFC's, rows scroll at the usual print size to their last line. */
    @Test
    @Config(qualifiers = "w393dp-h873dp-440dpi")
    fun rowsScrollToTheirEndOnAShorterScreen() {
        shot = Shot.Face(Scene.LIVE, View.PHONE)
        show()
        compose.onNodeWithText("ends the link.", substring = true).performScrollTo().assertIsDisplayed()
    }

    /** Settings' theme keys: one lit, the one chosen. */
    @Test
    fun theThemeKeysChooseOne() {
        var theme by mutableStateOf(ThemeChoice.SYSTEM)
        compose.setContent { SettingsScreen(FeedbackSettings(), about, {}, {}, {}, theme = theme, onTheme = { theme = it }) }
        themeKey("SYSTEM").assertIsSelected()
        // Read as a choice of three by TalkBack: radio buttons, in one group.
        for (label in listOf("SYSTEM", "LIGHT", "DARK")) themeKey(label).assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton))
        themeKey("DARK").performScrollTo().performClick()
        assertEquals(ThemeChoice.DARK, theme)
        themeKey("DARK").assertIsSelected()
        themeKey("SYSTEM").assertIsNotSelected()
        themeKey("LIGHT").assertIsNotSelected()
    }

    /** The system dark, LIGHT gives the aluminium plate. */
    @Test
    @Config(qualifiers = "+night")
    fun lightChosenOnADarkSystemIsLight() = assertPlate(ThemeChoice.LIGHT, dark = false)

    /** The system light, DARK gives the slate plate. */
    @Test
    fun darkChosenOnALightSystemIsDark() = assertPlate(ThemeChoice.DARK, dark = true)

    /** SYSTEM follows the system: dark here. */
    @Test
    @Config(qualifiers = "+night")
    fun systemOnADarkSystemIsDark() = assertPlate(ThemeChoice.SYSTEM, dark = true)

    /** The plate's top edge, drawn by [ReaderApp] with [theme], is slate when [dark], else aluminium. */
    private fun assertPlate(theme: ThemeChoice, dark: Boolean) {
        compose.setContent {
            ReaderApp(liveFeed(), MutableStateFlow(FeedbackSettings()), {}, about, { emptyList() }, {}, theme = theme)
        }
        val bitmap = compose.onRoot().captureToImage().asAndroidBitmap()
        val top = bitmap.getPixel(bitmap.width / 2, 2)
        val expected = (if (dark) Plate.Dark else Plate.Light).plateTop.toArgb()
        assertEquals("top edge ${Integer.toHexString(top)}", Color.red(expected).toFloat(), Color.red(top).toFloat(), 12f)
    }

    /** A theme key of Settings. */
    private fun themeKey(label: String) = compose.onNode(hasText(label) and isSelectable())

    @Test
    fun everyKeyIsAtLeast48DpSquare() {
        show()
        val min = with(compose.density) { 48.dp.toPx() } - 1f
        for (s in listOf(
            Shot.Face(Scene.LIVE), Shot.Face(Scene.PAIR), Shot.Face(Scene.PCS), Shot.Settings, Shot.Privacy, Shot.Scanner,
            Shot.Face(Scene.LIVE, View.LOG, review = held, at = later), Shot.Face(Scene.LIVE, View.LOG, review = opened(13), at = later),
            Shot.Face(Scene.LIVE, View.LOG, 1.5f, opened(13), later),
        )) {
            shot = s
            compose.waitForIdle()
            val small = compose.onAllNodes(hasClickAction()).fetchSemanticsNodes().filter {
                val bounds = it.touchBoundsInRoot
                // A row a list scrolled partly out of sight is cut by it, not small.
                val cut = it.boundsInRoot.height < it.size.height - 1 || it.boundsInRoot.width < it.size.width - 1
                !cut && (bounds.width < min || bounds.height < min)
            }
            val names = small.map { it.config.getOrNull(SemanticsProperties.ContentDescription) ?: it.config.getOrNull(SemanticsProperties.Text) }
            assertTrue("touch targets under 48 dp in $s: $names", small.isEmpty())
        }
    }

    @Test
    fun theSoftKeysChangeTheDisplay() {
        val feed = StillFeed(Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE)), Demo.stillAt(Scene.LIVE))
        compose.setContent {
            CompositionLocalProvider(LocalReducedMotion provides true) {
                LiveFaceplate(feed, FaceplateActions())
            }
        }
        key("PHONE").performClick()
        compose.onNodeWithText("THIS PHONE, AS ANDROID REPORTS IT").assertIsDisplayed()
        key("PHONE").assertIsSelected()
        key("LOG").performClick()
        compose.onNodeWithText("18 EXCHANGES, NEWEST FIRST").assertIsDisplayed()
        key("LIVE").performClick()
        compose.onNodeWithText("VERIFY").assertIsDisplayed()
    }

    @Test
    fun pcsOpensPairingAndAPcsRowAsksToForgetIt() {
        val probe = StillFeed(Demo.model(Scene.PROBE, Demo.stillAt(Scene.PROBE)), Demo.stillAt(Scene.PROBE))
        val pcs = StillFeed(Demo.model(Scene.PCS, Demo.stillAt(Scene.PCS)), Demo.stillAt(Scene.PCS))
        var feed by mutableStateOf(probe)
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("PCS").performClick()
        assertEquals(listOf("pair"), probe.calls)

        feed = pcs
        compose.onNodeWithText("LAB-PC").performClick()
        assertEquals(listOf("forget? LAB-PC"), pcs.calls)
    }

    /** The view the person chose stays while cards come and go (seen on a Pixel 6 while pairing). */
    @Test
    fun theChosenViewStaysWhenOneCardReplacesAnother() {
        val at = Demo.stillAt(Scene.PCS)
        val pairing = Demo.model(Scene.PCS, at)
        val feed = StillFeed(pairing, at)
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("CARD").performClick()
        key("CARD").assertIsSelected()
        for (card in listOf(CardState.None, CardState.Looking(at), CardState.InPlace(Demo.storage(Demo.memory), at), CardState.InPlace(Demo.card, at))) {
            feed.state.value = pairing.copy(reader = pairing.reader.copy(card = card))
            compose.waitForIdle()
            key("CARD").assertIsSelected()
        }
    }

    /** What the phone tells shows first; the same words again are news again; their going away keeps the view. */
    @Test
    fun newsTakesBackTheChosenViewItsGoingAwayDoesnt() {
        val at = Demo.stillAt(Scene.PCS)
        val pairing = Demo.model(Scene.PCS, at)
        val refused = pairing.copy(notice = LinkFeed.notice(Told.WRONG_CODE))
        val feed = StillFeed(pairing, at)
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("CARD").performClick()
        feed.state.value = refused
        compose.waitForIdle()
        key("PCS").assertIsSelected()
        compose.onNodeWithText("NOT THE CODE SHOWN NOW").assertIsDisplayed()
        key("CARD").performClick()
        feed.state.value = pairing
        compose.waitForIdle()
        key("CARD").assertIsSelected()
        feed.state.value = refused
        compose.waitForIdle()
        key("PCS").assertIsSelected()
    }

    /**
     * LIVE, while pairing, opens LIVE, though leaving pairing changes the link's state, which takes
     * the view chosen back: with no PC linked and a card in place, the view would be CARD.
     */
    @Test
    fun liveLeavesPairingForLive() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        val none = live.copy(link = LinkState.None("DESKTOP-1"), exchanges = emptyList(), running = null, fault = null)
        val feed = StillFeed(none.copy(link = LinkState.Pairing(emptyList())), at).apply { left = none }
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("PCS").assertIsSelected()
        key("LIVE").performClick()
        compose.waitForIdle()
        key("LIVE").assertIsSelected()
        // The state after that takes the view back, as before.
        feed.state.value = none.copy(link = LinkState.Pairing(emptyList()))
        compose.waitForIdle()
        key("PCS").assertIsSelected()
    }

    /** Android may make the activity again (a theme, the font size): the view chosen stays. */
    @Test
    fun theChosenViewOutlivesARecreatedActivity() {
        val restoration = StateRestorationTester(compose)
        val feed = StillFeed(Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE)), Demo.stillAt(Scene.LIVE))
        restoration.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("PHONE").performClick()
        restoration.emulateSavedInstanceStateRestore()
        key("PHONE").assertIsSelected()
    }

    @Test
    fun theValueToCompareReadsAloudDigitByDigit() {
        shot = Shot.Face(Scene.PAIR)
        show()
        compose.onNodeWithText("COMPARE WITH APDUSTUDIO’S WINDOW").assertIsDisplayed()
        compose.onNodeWithContentDescription("Value 4 F 2 A   9 C 1 D   7 7 E 0   B 3 1 5").assertExists()
        compose.onNodeWithContentDescription("Stop pairing").assertExists()
    }

    private fun liveFeed() = StillFeed(Demo.model(Scene.LIVE, heldAt), heldAt)

    /** The feed moves on to [later]: two more exchanges. */
    private fun StillFeed.moveOn() {
        at = later
        state.value = Demo.model(Scene.LIVE, later)
        compose.waitForIdle()
    }

    /** The status line, which TalkBack reads as one while past exchanges are read. */
    private fun past(number: Int) = compose.onNodeWithContentDescription("Past exchange $number,", substring = true)

    private fun row(number: Int) = compose.onNode(hasContentDescription("Exchange $number,", substring = true) and hasClickAction())

    /** A row under LIVE opens its exchange in full, marked as past; LIVE goes back to live. */
    @Test
    fun aRowUnderLiveOpensItsExchangeAndLiveGoesBack() {
        val feed = liveFeed()
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        row(17).assertHeightIsAtLeast(36.dp).performClick()
        past(17).assertExists()
        compose.onNodeWithText("READ BINARY").assertIsDisplayed()
        compose.onNodeWithContentDescription("The card took 9.3 milliseconds").assertExists()
        compose.onNodeWithContentDescription("Past exchange 17, sent", substring = true).assertExists()
        compose.onNodeWithContentDescription("Exchange 2 of 18, newest first").assertExists()
        key("LOG").assertIsSelected()
        key("LIVE").performClick()
        compose.onNodeWithText("VERIFY").assertIsDisplayed()
        past(17).assertDoesNotExist()
    }

    /** LOG holds still while exchanges come, and counts them; LOG again brings them in. */
    @Test
    fun theLogHoldsStillAndCountsTheNewOnes() {
        val feed = liveFeed()
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("LOG").performClick()
        feed.moveOn()
        compose.onNodeWithContentDescription("2 new exchanges since", substring = true).assertExists()
        compose.onNodeWithContentDescription("Past exchanges 1 to 18,", substring = true).assertExists()
        row(20).assertDoesNotExist()
        key("LOG").performClick()
        compose.onNodeWithContentDescription("2 new exchanges since", substring = true).assertDoesNotExist()
        compose.onNodeWithContentDescription("Past exchanges 1 to 20,", substring = true).assertExists()
        row(20).assertExists()
    }

    /** OLDER and NEWER step through the held exchanges, and stop at their ends; so does a swipe. */
    @Test
    fun theKeysAndASwipeStepThroughTheHeldExchanges() {
        val feed = liveFeed()
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("LOG").performClick()
        row(18).performClick()
        past(18).assertExists()
        compose.onNodeWithContentDescription("Newer exchange").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Older exchange").assertIsEnabled().performClick()
        past(17).assertExists()
        // A swipe to the left, from inside the display: the newer.
        val y = compose.onNodeWithText("THE CARD TOOK").fetchSemanticsNode().boundsInRoot.center.y
        compose.onRoot().performTouchInput { swipe(Offset(width * 0.75f, y), Offset(width * 0.25f, y)) }
        past(18).assertExists()
        // To the right: the older.
        compose.onRoot().performTouchInput { swipe(Offset(width * 0.25f, y), Offset(width * 0.75f, y)) }
        past(17).assertExists()
        // A short one is no swipe.
        compose.onRoot().performTouchInput { swipe(Offset(width * 0.5f, y), Offset(width * 0.5f - 20.dp.toPx(), y)) }
        past(17).assertExists()
    }

    /** The faceplate is drawn again while a finger swipes (a new exchange, the trace's tick): the swipe still steps. */
    @Test
    fun aSwipeStepsThoughTheFaceplateIsDrawnAgainMidway() {
        val feed = liveFeed()
        compose.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("LOG").performClick()
        row(17).performClick()
        val y = compose.onNodeWithText("THE CARD TOOK").fetchSemanticsNode().boundsInRoot.center.y
        compose.onRoot().performTouchInput {
            down(Offset(width * 0.75f, y))
            moveBy(Offset(-width * 0.15f, 0f))
        }
        feed.moveOn()
        compose.onRoot().performTouchInput {
            moveBy(Offset(-width * 0.35f, 0f))
            up()
        }
        past(18).assertExists()
    }

    /**
     * With large fonts the display scrolls, but not its status line: a past exchange keeps its
     * mark however far down. Its keys come before its bytes, and the next one opens at its top.
     */
    @Test
    fun withLargeFontsThePastMarkStaysAndTheNextOpensAtItsTop() {
        val feed = liveFeed()
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 1.5f)) { LiveFaceplate(feed, FaceplateActions()) }
        }
        key("LOG").performClick()
        row(14).performScrollTo().performClick()
        compose.onNodeWithContentDescription("Older exchange").assertIsDisplayed()
        val scroller = compose.onNode(hasScrollAction())
        scroller.performSemanticsAction(SemanticsActions.ScrollBy) { assertTrue(it(0f, 1_000_000f)) }
        past(14).assertIsDisplayed()
        compose.onNodeWithContentDescription("Older exchange").performScrollTo().performClick()
        past(13).assertIsDisplayed()
        assertEquals(0f, scroller.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value())
    }

    /** With large fonts each view opens at its top, though CARD, PHONE and HELP are all rows. */
    @Test
    fun withLargeFontsEachViewOpensAtItsTop() {
        val feed = liveFeed()
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 1.5f)) { LiveFaceplate(feed, FaceplateActions()) }
        }
        key("CARD").performClick()
        val scroller = compose.onNode(hasScrollAction())
        scroller.performSemanticsAction(SemanticsActions.ScrollBy) { assertTrue(it(0f, 1_000_000f)) }
        assertTrue(scroller.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value() > 0f)
        key("PHONE").performClick()
        assertEquals(0f, compose.onNode(hasScrollAction()).fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value())
    }

    /** Back from an exchange goes to the held list, which shows again the one read last. */
    @Test
    fun backFromAnExchangeGoesToTheList() {
        val feed = liveFeed()
        var back: OnBackPressedDispatcher? = null
        compose.setContent {
            back = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
            LiveFaceplate(feed, FaceplateActions())
        }
        key("LOG").performClick()
        row(18).performClick()
        compose.onNodeWithContentDescription("Older exchange").performClick()
        compose.runOnUiThread { back!!.onBackPressed() }
        compose.onNodeWithText("18 EXCHANGES, NEWEST FIRST").assertIsDisplayed()
        row(17).assertIsDisplayed()
        key("LOG").assertIsSelected()
    }

    /** What LOG holds is never in the saved state: Android making the activity again holds anew. */
    @Test
    fun theHeldExchangesAreNotSaved() {
        val restoration = StateRestorationTester(compose)
        val feed = liveFeed()
        restoration.setContent { LiveFaceplate(feed, FaceplateActions()) }
        key("LOG").performClick()
        feed.moveOn()
        compose.onNodeWithContentDescription("2 new exchanges since", substring = true).assertExists()
        restoration.emulateSavedInstanceStateRestore()
        key("LOG").assertIsSelected()
        compose.onNodeWithContentDescription("2 new exchanges since", substring = true).assertDoesNotExist()
        row(20).assertExists()
    }

    /** With large fonts, the past exchange is a plain list, its keys still there. */
    @Test
    fun largeFontShowsThePastAsAPlainList() {
        shot = Shot.Face(Scene.LIVE, View.LOG, 1.5f, opened(13), later)
        show()
        compose.onNodeWithText("ANSWER").assertExists()
        compose.onNodeWithText("RECORD NOT FOUND").assertExists()
        compose.onNodeWithContentDescription("Older exchange").assertExists()
        compose.onNodeWithContentDescription("Newer exchange").assertExists()
    }

    /**
     * With large fonts, a fault is listed as one: "FAULT: NO ANSWER IN TIME", its command on a line
     * of its own, the time it had rather than who sent it, and no readout of dashes.
     */
    @Test
    fun largeFontSaysWhatHappenedToAFault() {
        shot = Shot.Face(Scene.LOST, null, 1.5f)
        show()
        val inDisplay = hasAnyAncestor(hasScrollAction())
        compose.onNode(hasText("FAULT") and inDisplay).assertExists()
        compose.onNode(hasText("NO ANSWER IN TIME") and inDisplay).assertExists()
        compose.onNodeWithText("NO ANSWER IN TIME · FAULT").assertDoesNotExist()
        compose.onNode(hasText("COMMAND") and inDisplay).assertExists()
        compose.onNode(hasText("GET DATA") and inDisplay).assertExists()
        compose.onNodeWithText("TIME IT HAD").assertExists()
        compose.onNode(hasText("0.30 S") and inDisplay).assertExists()
        compose.onNodeWithText("IT HAD 0.30 S").assertDoesNotExist()
        compose.onNodeWithText("FROM").assertDoesNotExist()
        compose.onNodeWithText("NO ANSWER").assertDoesNotExist()
        compose.onNodeWithText("----").assertDoesNotExist()
    }

    /** With large fonts, a command that ran says who sent it. */
    @Test
    fun largeFontSaysWhoSentACommand() {
        shot = Shot.Face(Scene.LIVE, null, 1.5f)
        show()
        compose.onNodeWithText("FROM").assertExists()
        compose.onNodeWithText("WHAT HAPPENED").assertDoesNotExist()
        compose.onNode(hasText("COMMAND") and hasAnyAncestor(hasScrollAction())).assertExists()
        // Its readout keeps its line.
        compose.onNode(hasText("LAST COMMAND") and hasAnyAncestor(hasScrollAction())).assertExists()
    }

    /** A soft key: the display may show the same word. */
    private fun key(label: String) = compose.onNode(hasText(label) and isSelectable())

    /** A feed that stays at one moment, and notes what it was asked; [left]: the model after pairing. */
    private class StillFeed(model: ReaderModel, var at: Long) : ReaderFeed {
        val calls = mutableListOf<String>()
        var left: ReaderModel? = null
        val state = MutableStateFlow(model)
        override val model: StateFlow<ReaderModel> = state
        override fun now() = at
        override fun stop() = Unit
        override fun link() = Unit
        override fun pair() {
            calls += "pair"
        }
        override fun scan() = Unit
        override fun leavePairing(all: Boolean) {
            left?.let { state.value = it }
        }
        override fun askForget(id: String) {
            calls += "forget? $id"
        }
    }
}
