// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.content.res.Configuration
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import com.ialto.apdustudio.model.AntennaMark
import com.ialto.apdustudio.model.Demo
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.Scene
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.nfc.Antenna
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.abs

/**
 * PLACE THE CARD on the phones it is tried on: the card's mark over the antenna, or an arrow up to
 * an antenna above the display, and how to lay the card under it, both without scrolling, at the
 * font sizes the instrument layout serves, whatever follows them in the text. Where no mark can
 * show over the antenna, none shows, and the foot doesn't say there is one.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34])
class MarkOverTheAntennaTest {
    @get:Rule
    val compose = createComposeRule()

    private var scale by mutableStateOf(1f)
    private var antenna by mutableStateOf(Demo.phone.antenna as Antenna.Declared)

    private val pixel6 = ScreenGeometry(1080, 2400, 411f, 411f)
    private val pixel6Antenna = Demo.phone.antenna as Antenna.Declared

    /** The Pixel 11 Pro: 1080 by 2410 pixels at about 416 per inch, its antenna at its top. */
    private val pixel11Pro = ScreenGeometry(1080, 2410, 415.636f, 416.421f)
    private val pixel11ProAntenna = Antenna.Declared(23, 16, 69, 150)

    private val markFoot = "THE MARK IS WHERE THIS PHONE SAYS ITS ANTENNA IS"

    private fun nodes(text: String) =
        compose.onAllNodesWithText(text, substring = true, useUnmergedTree = true).fetchSemanticsNodes().filter { it.layoutInfo.isPlaced }

    private fun tagged(tag: String) =
        compose.onAllNodesWithTag(tag, useUnmergedTree = true).fetchSemanticsNodes().filter { it.layoutInfo.isPlaced }

    private val SemanticsNode.rect get() = Rect(positionInRoot, Size(size.width.toFloat(), size.height.toFloat()))

    private fun layoutOf(node: SemanticsNode): TextLayoutResult {
        val layouts = mutableListOf<TextLayoutResult>()
        assertTrue(node.config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(layouts) == true)
        return layouts.single()
    }

    /** PLACE THE CARD on a phone whose screen is [screen], declaring the antenna set, [first] at first. */
    private fun show(screen: ScreenGeometry?, first: Antenna.Declared) {
        antenna = first
        val at = Demo.stillAt(Scene.FIRST)
        compose.setContent {
            val model = Demo.model(Scene.FIRST, at).let { it.copy(phone = it.phone.copy(antenna = antenna)) }
            val plate = Panel.describe(model, null, at)
            CompositionLocalProvider(LocalPlate provides Plate.Dark, LocalReducedMotion provides true, LocalScreen provides screen) {
                val context = LocalContext.current
                val scaled = context.createConfigurationContext(Configuration(LocalConfiguration.current).apply { fontScale = scale })
                CompositionLocalProvider(LocalDensity provides Density(scaled)) {
                    Box(Modifier.fillMaxSize()) { FaceplateScreen(plate, FaceplateActions()) }
                }
            }
        }
        compose.waitForIdle()
    }

    /** The display's bottom, below which the message scrolls. */
    private fun displayBottom(above: Float): Float =
        compose.onAllNodes(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNodes()
            .filter { it.positionInRoot.y <= above }
            .minBy { it.size.height }
            .let { it.positionInRoot.y + it.size.height }

    /** How to lay the card, up to the CARD lamp, ends above the display's bottom. */
    private fun theLayingWordsShow(why: String, words: SemanticsNode, display: Float) {
        val text = words.config[SemanticsProperties.Text].single().text
        val laid = layoutOf(words).let { it.getLineBottom(it.getLineForOffset(text.indexOf("finds it.") + 8)) }
        assertTrue("$why, how to lay the card ends past the display", words.positionInRoot.y + laid <= display + 0.5f)
    }

    private fun theMarkStaysOverTheAntenna(screen: ScreenGeometry) {
        show(screen, pixel6Antenna)
        val antenna = AntennaMark.onScreen(pixel6Antenna, screen)!!.second
        for (s in listOf(1f, 1.15f)) {
            scale = s
            compose.waitForIdle()
            val density = compose.density.density
            val mark = tagged("card-mark").single().rect
            val words = nodes("Lay the card flat").single()
            val display = displayBottom(words.positionInRoot.y)
            assertEquals("at ×$s, the mark's middle, in dp", antenna / density, mark.center.y / density, 1f)
            assertTrue("at ×$s, the mark ends at ${mark.bottom / density} dp, past the display's ${display / density}", mark.bottom <= display + 0.5f)
            assertTrue("at ×$s, how to lay the card comes after the mark", words.positionInRoot.y > mark.bottom)
            theLayingWordsShow("at ×$s", words, display)
            assertEquals(1, nodes(markFoot).size)
        }
    }

    /** The Pixel 6: 1080 by 2400 pixels at about 411 per inch, 411 by 914 dp. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun onThePixel6() = theMarkStaysOverTheAntenna(pixel6)

    /**
     * A phone of the Poco X3 NFC's size, 1080 by 2400 pixels at about 395 per inch, 393 by 873 dp,
     * declaring the Pixel 6's antenna: the Poco itself, on Android 12, declares none.
     */
    @Test
    @Config(qualifiers = "w393dp-h873dp-440dpi")
    fun onAPhoneOfThePocosSize() = theMarkStaysOverTheAntenna(ScreenGeometry(1080, 2400, 395f, 395f))

    /** The Pixel 11 Pro's antenna is under the app's top: an arrow points up to it, no mark. */
    @Test
    @Config(qualifiers = "w411dp-h918dp-420dpi")
    fun onThePixel11ProAnArrowPointsUpToTheAntenna() {
        show(pixel11Pro, pixel11ProAntenna)
        val (x, _) = AntennaMark.onScreen(pixel11ProAntenna, pixel11Pro)!!
        for (s in listOf(1f, 1.15f)) {
            scale = s
            compose.waitForIdle()
            val density = compose.density.density
            val arrow = tagged("antenna-arrow").single().rect
            val words = nodes("then the top of the phone over the card’s middle").single()
            val display = displayBottom(words.positionInRoot.y)
            assertEquals("at ×$s, the arrow's shaft, in dp", x / density, arrow.center.x / density, 1f)
            assertTrue("at ×$s, the arrow comes before how to lay the card", arrow.bottom <= words.positionInRoot.y)
            assertEquals(1, nodes("ANTENNA ABOVE").size)
            theLayingWordsShow("at ×$s", words, display)
            assertTrue(tagged("card-mark").isEmpty())
            assertEquals(1, nodes("THIS PHONE SAYS ITS ANTENNA IS AT ITS TOP").size)
            assertTrue(nodes(markFoot).isEmpty())
        }
    }

    /** An antenna above the screen's top edge, under the phone's frame: the arrow too. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun anAntennaAboveTheScreensEdgeGetsTheArrow() {
        val high = Antenna.Declared(36, 2, 72, 157)
        show(pixel6, high)
        val density = compose.density.density
        val (x, y) = AntennaMark.position(high, pixel6)!!
        assertTrue("above the screen", y < 0)
        assertEquals(x / density, tagged("antenna-arrow").single().rect.center.x / density, 1f)
        assertTrue(tagged("card-mark").isEmpty())
    }

    /** An antenna below the screen's bottom edge: no mark, and words that need none. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun anAntennaBelowTheScreensEdgeGetsNoMark() {
        show(pixel6, Antenna.Declared(36, 155, 72, 157))
        assertTrue(tagged("card-mark").isEmpty() && tagged("antenna-arrow").isEmpty())
        assertEquals(1, nodes("Move the card slowly over the back of the phone").size)
        assertEquals(1, nodes("THIS PHONE SAYS ITS ANTENNA IS LOW ON ITS BACK").size)
    }

    /** An antenna off the screen on a side: no mark, and the foot says where to see it. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun anAntennaOffASideGetsNoMark() {
        val aside = Antenna.Declared(1, 80, 72, 157)
        show(pixel6, aside)
        assertTrue("off the screen", AntennaMark.position(aside, pixel6)!!.first < 0)
        assertTrue(tagged("card-mark").isEmpty() && tagged("antenna-arrow").isEmpty())
        assertEquals(1, nodes("Move the card slowly over the back of the phone").size)
        assertEquals(1, nodes("THE PHONE KEY BELOW SHOWS WHERE THE ANTENNA IS").size)
    }

    /** Until the display's place is known, no mark: one drawn at a guess would jump the next frame. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun noMarkShowsBeforeTheDisplaysPlaceIsKnown() {
        compose.mainClock.autoAdvance = false
        show(pixel6, pixel6Antenna)
        assertTrue(tagged("card-mark").isEmpty())
        compose.mainClock.advanceTimeByFrame()
        assertEquals(1, tagged("card-mark").size)
    }

    /**
     * With large fonts the whole display scrolls: what the message says, its foot, and where its
     * mark or arrow stands in it are chosen as it stands unscrolled, and stay so as it scrolls.
     */
    private fun scrollingChangesNothing(screen: ScreenGeometry, a: Antenna.Declared, tag: String, foot: String) {
        scale = 1.5f
        show(screen, a)
        fun seen(): List<Any> {
            val title = nodes("PLACE THE CARD").single().positionInRoot
            val words = nodes("Lay the card flat").single().config[SemanticsProperties.Text].single().text
            val shown = tagged(tag).single().positionInRoot - title
            return listOf(words, shown, nodes(foot).size, tagged("card-mark").size + tagged("antenna-arrow").size)
        }
        val before = seen()
        val top = nodes("PLACE THE CARD").single().positionInRoot.y
        val display = compose.onAllNodes(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNodes()
            .filter { it.positionInRoot.y <= top && top <= it.positionInRoot.y + it.size.height }
            .minBy { it.size.height }
        compose.onNode(SemanticsMatcher("the display") { it.id == display.id }, useUnmergedTree = true)
            .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 100_000f) }
        compose.waitForIdle()
        assertTrue("the message scrolled", nodes("PLACE THE CARD").single().positionInRoot.y < top)
        assertEquals(before, seen())
        assertEquals(1, nodes(foot).size)
    }

    @Test
    @Config(qualifiers = "w411dp-h918dp-420dpi")
    fun onThePixel11ProScrollingChangesNothing() =
        scrollingChangesNothing(pixel11Pro, pixel11ProAntenna, "antenna-arrow", "THIS PHONE SAYS ITS ANTENNA IS AT ITS TOP")

    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun onThePixel6ScrollingChangesNothing() = scrollingChangesNothing(pixel6, pixel6Antenna, "card-mark", markFoot)

    /** The screen's size unknown: the antenna can't be placed, no mark. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun anUnknownScreenGetsNoMark() {
        show(ScreenGeometry(1080, 2400, 0f, 0f), pixel6Antenna)
        assertTrue(tagged("card-mark").isEmpty() && tagged("antenna-arrow").isEmpty())
        assertEquals(1, nodes("THE PHONE KEY BELOW SHOWS WHERE THE ANTENNA IS").size)
        assertTrue(nodes(markFoot).isEmpty())
    }

    /** No screen given at all: the same. */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun noScreenGetsNoMark() {
        show(null, pixel6Antenna)
        assertTrue(tagged("card-mark").isEmpty() && tagged("antenna-arrow").isEmpty())
        assertEquals(1, nodes("THE PHONE KEY BELOW SHOWS WHERE THE ANTENNA IS").size)
        assertTrue(nodes(markFoot).isEmpty())
    }

    /**
     * The rule under all the others: the foot says the mark is where the antenna is only when the
     * mark covers it. The mark's middle may stand off the antenna by half the mark's size at most:
     * just under the title, where the mark can't rise higher, by up to half its height, 50 dp,
     * about 8 mm on these phones. Swept over antennas from the phone's top to its bottom, at its
     * middle and near its sides, with the instrument layout and, unscrolled, the plain one.
     */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun theFootSaysTheMarkIsOverTheAntennaOnlyWhenItIs() {
        show(pixel6, pixel6Antenna)
        val density = compose.density.density
        var marked = 0
        var unmarked = 0
        for (s in listOf(1f, 1.5f)) for (xMm in listOf(6, 36, 66)) {
            for (yMm in 0..157 step 3) {
                val a = Antenna.Declared(xMm, yMm, 72, 157)
                antenna = a
                scale = s
                compose.waitForIdle()
                val where = "at ×$s, antenna at X $xMm, Y $yMm mm"
                val marks = tagged("card-mark")
                if (nodes(markFoot).isNotEmpty()) {
                    marked++
                    val mark = marks.single().rect
                    val (x, y) = AntennaMark.position(a, pixel6)!!
                    assertTrue("$where: the mark's middle ${(mark.center.x - x) / density} dp beside it", abs(mark.center.x - x) <= mark.width / 2 + 1)
                    assertTrue("$where: the mark's middle ${(mark.center.y - y) / density} dp off it", abs(mark.center.y - y) <= mark.height / 2 + 1)
                } else {
                    unmarked++
                    assertTrue("$where: a mark without its foot", marks.isEmpty())
                }
            }
        }
        assertTrue("the sweep met marks ($marked) and none ($unmarked)", marked > 0 && unmarked > 0)
    }
}
