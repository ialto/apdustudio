// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.content.res.Configuration
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.link.Tech
import com.ialto.apdustudio.model.Content
import com.ialto.apdustudio.model.Demo
import com.ialto.apdustudio.model.Exchange
import com.ialto.apdustudio.model.Fault
import com.ialto.apdustudio.model.LinkState
import com.ialto.apdustudio.model.PairedPc
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.ReaderModel
import com.ialto.apdustudio.model.Review
import com.ialto.apdustudio.model.Scene
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.model.View
import com.ialto.apdustudio.nfc.CardFacts
import com.ialto.apdustudio.nfc.CardInfo
import com.ialto.apdustudio.nfc.CardState
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.NfcPower
import com.ialto.apdustudio.nfc.Pcsc
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The faceplate on a small phone, 360 by 740 dp, where the display is shortest and narrowest:
 * what must stay whole there, at the font sizes the instrument layout serves (up to 1.15).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h740dp-xhdpi")
class NarrowScreensTest {
    @get:Rule
    val compose = createComposeRule()

    private var face by mutableStateOf(Face(Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE)), Demo.stillAt(Scene.LIVE)))

    private class Face(
        val model: ReaderModel,
        val at: Long,
        val view: View? = null,
        val review: Review? = null,
        val fontScale: Float = 1f,
        /** The faceplate's height, when not the window's. */
        val height: Dp? = null,
    )

    private fun show(f: Face) {
        face = f
        compose.setContent {
            CompositionLocalProvider(LocalPlate provides Plate.Dark, LocalReducedMotion provides true, LocalScreen provides ScreenGeometry(720, 1480, 320f, 320f)) {
                // Android's own density for the font scale, which scales large text less than small (from 1.03).
                val context = LocalContext.current
                val scaled = context.createConfigurationContext(Configuration(LocalConfiguration.current).apply { fontScale = face.fontScale })
                CompositionLocalProvider(LocalDensity provides Density(scaled)) {
                    Box(face.height?.let { Modifier.fillMaxWidth().height(it) } ?: Modifier.fillMaxSize()) {
                        FaceplateScreen(Panel.describe(face.model, face.view, face.at, face.review), FaceplateActions())
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    private fun placed(text: String): List<SemanticsNode> =
        compose.onAllNodesWithText(text, useUnmergedTree = true).fetchSemanticsNodes().filter { it.layoutInfo.isPlaced }

    private fun ellipsized(node: SemanticsNode): Boolean {
        val layouts = mutableListOf<TextLayoutResult>()
        assertTrue(node.config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(layouts) == true)
        return layouts.single().let { r -> (0 until r.lineCount).any { r.isLineEllipsized(it) } }
    }

    /** The rows under the exchange are drawn whole, or not at all; never cut by the display's edge. */
    @Test
    @Config(qualifiers = "w360dp-h1000dp-xhdpi")
    fun theRowsUnderTheExchangeAreWholeOrAbsent() {
        val at = Demo.stillAt(Scene.LIVE)
        val model = Demo.model(Scene.LIVE, at)
        val previous = Panel.describe(model, null, at).let { (it.content as Content.ExchangeView).panel.previous.map { r -> r.number.toString() } }
        show(Face(model, at, height = 700.dp))
        val counts = mutableSetOf<Int>()
        for (h in 700..960 step 20) {
            face = Face(model, at, height = h.dp)
            compose.waitForIdle()
            // Unclipped: a row cut by the display's edge ends past it.
            val display = compose.onNode(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNode().let { it.positionInRoot.y + it.size.height }
            val shown = previous.filter { n -> placed(n).isNotEmpty() }
            for (n in shown) {
                val row = placed(n).single()
                assertTrue("at $h dp, row $n ends at ${row.positionInRoot.y + row.size.height}, past $display", row.positionInRoot.y + row.size.height <= display + 0.5f)
            }
            // The latest first: the older ones give way first.
            assertEquals("at $h dp", previous.take(shown.size), shown)
            counts += shown.size
        }
        // Some heights hold none, some all: the check has rows to check.
        assertTrue("$counts", 0 in counts && previous.size in counts)
    }

    /** The message under the status line starts below it, and isn't drawn over it. */
    @Test
    fun aMessageStartsBelowTheStatusLine() {
        show(Face(Demo.model(Scene.FIRST, Demo.stillAt(Scene.FIRST)), Demo.stillAt(Scene.FIRST)))
        val status = placed("NO PC LINKED").single().boundsInRoot
        val title = placed("PLACE THE CARD").single().boundsInRoot
        assertTrue("the title's top ${title.top} is above the status line's bottom ${status.bottom}", title.top >= status.bottom)
    }

    /** A long command name gives way to its badge, which says that the command doesn't only read. */
    @Test
    fun aLongNameLeavesTheBadgeShown() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        val last = live.exchanges.last()
        val long = Exchange(
            last.number, "INTERNAL AUTHENTICATE", false, null, "SCRIPT", Hex.parse("00 88 00 00 08 01 02 03 04 05 06 07 08 00"),
            Hex.parse("A1 B2 C3 D4"), 0x9000, "SUCCESS", false, 41_000_000, last.sentAtMs, last.key,
        )
        show(Face(live.copy(exchanges = live.exchanges.dropLast(1) + long), at))
        compose.onNodeWithText("DOESN’T ONLY READ", useUnmergedTree = true).assertIsDisplayed()
        // The name wraps beside it, whole, rather than "INTERNAL A…".
        val name = layoutOf(placed("INTERNAL AUTHENTICATE").single())
        assertEquals(2, name.lineCount)
        assertFalse(name.isLineEllipsized(1))
        // Larger, a word too long to fit beside the badge puts the badge under the name.
        face = Face(live.copy(exchanges = live.exchanges.dropLast(1) + long), at, fontScale = 1.15f)
        compose.waitForIdle()
        val larger = placed("INTERNAL AUTHENTICATE").single()
        val words = layoutOf(larger)
        for (line in 0 until words.lineCount) assertFalse(words.isLineEllipsized(line))
        val chip = placed("DOESN’T ONLY READ").single()
        assertTrue(chip.boundsInRoot.top >= larger.boundsInRoot.bottom - 1)
    }

    /**
     * At a font scale of 1.15, LOG's times and marks are whole: the grid's columns grow with
     * the text. At the Pixel 6's density, where the old columns fell short by a pixel.
     */
    @Test
    @Config(qualifiers = "w411dp-h914dp-420dpi")
    fun theTimesAreWholeAtALargerFont() {
        val heldAt = Demo.stillAt(Scene.LIVE)
        val later = Demo.START_MS + 4_700
        show(Face(Demo.model(Scene.LIVE, later), later, View.LOG, Review(Demo.model(Scene.LIVE, heldAt).exchanges), fontScale = 1.15f))
        // The times, and the mark that opens each row.
        val cells = placed("11.2 MS") + placed("9.3 MS") + placed("6.1 MS") + placed("›")
        assertTrue(cells.size >= 4)
        for (c in cells) assertFalse("${c.config.getOrNull(SemanticsProperties.Text)} is cut", ellipsized(c))
    }
    /** A card with a 10-byte UID and long historical bytes, in place, with ApduStudio linked. */
    private fun longCard(view: View?): Face {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        val historical = "APDUSTUDIO DEMO".toByteArray()
        val facts = CardFacts(Tech.A, Hex.parse("08 A1 B2 C3 D4 E5 F6 07 18 29"), atqa = Hex.parse("44 00"), sak = Hex.parse("20"), historical = historical)
        val card = CardState.InPlace(CardInfo(facts, Pcsc.atrTypeA(historical), Demo.limits), at - 5_000)
        return Face(live.copy(reader = live.reader.copy(card = card)), at, view)
    }

    private fun layoutOf(node: SemanticsNode): TextLayoutResult {
        val layouts = mutableListOf<TextLayoutResult>()
        assertTrue(node.config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(layouts) == true)
        return layouts.single()
    }

    /** Two captions that don't fit on one line don't run together: the right one gives way. */
    @Test
    fun captionsThatDontFitTogetherLeaveTheLeftOne() {
        val style = TextStyle(fontFamily = Fonts.mono, fontSize = 10.sp, letterSpacing = 0.14.em)
        var width by mutableStateOf(200.dp)
        compose.setContent {
            Box(Modifier.width(width)) { EitherSide("COMMAND TIMES, LAST 10 S", "HEIGHT: TIME, LOG", style) }
        }
        compose.waitForIdle()
        assertTrue(placed("HEIGHT: TIME, LOG").isEmpty())
        assertTrue(placed("COMMAND TIMES, LAST 10 S").single().layoutInfo.isPlaced)
        width = 600.dp
        compose.waitForIdle()
        val left = placed("COMMAND TIMES, LAST 10 S").single().boundsInRoot
        val right = placed("HEIGHT: TIME, LOG").single().boundsInRoot
        assertTrue("$left runs into $right", left.right <= right.left)
    }

    /** An exchange read again shows its bytes at 360 dp: they scroll with the rest, not in a sliver. */
    @Test
    fun aPastExchangeShowsItsBytes() {
        val heldAt = Demo.stillAt(Scene.LIVE)
        val later = Demo.START_MS + 4_700
        val held = Review(Demo.model(Scene.LIVE, heldAt).exchanges)
        show(Face(Demo.model(Scene.LIVE, later), later, View.LOG, held.opening(held.held.first { it.number == 14 }.key)))
        val viewport = compose.onAllNodes(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNodes().first().boundsInRoot
        // Below the fold at this size: scrolled to, they show whole lines, not a sliver.
        compose.onNode(hasText("00 B0", substring = true), useUnmergedTree = true).performScrollTo()
        compose.waitForIdle()
        val bytes = compose.onAllNodesWithText("00 B0", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        val line = layoutOf(bytes).let { it.getLineBottom(0) - it.getLineTop(0) }
        val shown = minOf(viewport.bottom, bytes.boundsInRoot.bottom) - maxOf(viewport.top, bytes.boundsInRoot.top)
        assertTrue("$shown px of the bytes shown, a line being $line", shown >= line)
    }

    /** A key stands on its value's first line, however many lines the value takes. */
    @Test
    fun aKeyStandsOnItsValuesFirstLine() {
        show(longCard(View.CARD))
        val key = placed("HISTORICAL").single().boundsInRoot
        val value = compose.onAllNodesWithText("\"APDUSTUDIO DEMO\"", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        assertTrue(layoutOf(value).lineCount > 1)
        assertEquals(key.top, value.boundsInRoot.top, 1f)
    }

    /** The bay shortens a long UID to whole bytes, never half a byte, and TalkBack reads it whole. */
    @Test
    fun theBayShowsWholeBytes() {
        show(longCard(null))
        val node = compose.onAllNodesWithText("NFC-A · ISO-DEP", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        val layout = layoutOf(node)
        assertFalse(layout.isLineEllipsized(0))
        val shown = layout.layoutInput.text.text
        assertTrue(shown, shown.contains("…"))
        assertTrue(shown, shown.substringAfterLast("· ").split(' ').all { it == "…" || it.matches(Regex("[0-9A-F]{2}")) })
        assertEquals(listOf("NFC-A · ISO-DEP · 08 A1 B2 C3 D4 E5 F6 07 18 29"), node.config.getOrNull(SemanticsProperties.ContentDescription))
    }

    /** A long PC name gives way before the transport, and TalkBack reads the line whole. */
    @Test
    @Config(qualifiers = "w360dp-h740dp-420dpi")
    fun theStatusLineCutsThePcsNameFirst() {
        val at = Demo.stillAt(Scene.LIVE)
        val model = Demo.model(Scene.LIVE, at).copy(link = LinkState.Linked("WORKSTATION-OF-THE-LAB-2", "WI-FI", 9))
        show(Face(model, at, fontScale = 1.15f))
        val node = compose.onAllNodesWithText("LINKED · WORK", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        val layout = layoutOf(node)
        val shown = layout.layoutInput.text.text
        assertFalse(layout.isLineEllipsized(0))
        assertTrue(shown, shown.endsWith("… · WI-FI"))
        assertEquals(listOf("LINKED · WORKSTATION-OF-THE-LAB-2 · WI-FI"), node.config.getOrNull(SemanticsProperties.ContentDescription))
    }

    /** Before the first command, no arrow stands alone. */
    @Test
    fun readyShowsNoLoneArrows() {
        val at = Demo.stillAt(Scene.LIVE)
        show(Face(Demo.model(Scene.LIVE, at).copy(exchanges = emptyList()), at))
        compose.onNodeWithText("READY", useUnmergedTree = true).assertIsDisplayed()
        assertTrue(placed("> ").isEmpty())
        assertTrue(placed("< ").isEmpty())
    }

    /** A PC's row, which can be touched, keeps room at its end for a mark, as LOG's rows do; TalkBack reads none. */
    @Test
    fun aPcsRowEndsWithAMark() {
        val at = Demo.stillAt(Scene.PCS)
        show(Face(Demo.model(Scene.PCS, at), at, View.PCS))
        val row = compose.onNode(hasClickAction() and hasText("LAB-PC", substring = true)).fetchSemanticsNode().boundsInRoot
        val value = compose.onAllNodesWithText("LAST LINKED 3", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }.boundsInRoot
        assertTrue("$value ends at the row's end, $row", value.right <= row.right - 10f)
        assertTrue(compose.onAllNodesWithText("›", substring = true).fetchSemanticsNodes().isEmpty())
    }

    /** The grid's character is the glyph's width at every font scale, Android's scaling included. */
    @Test
    fun theGridsCharacterIsTheGlyphsWidth() {
        var scale by mutableStateOf(1f)
        var expected = 0f
        var measured = 0
        compose.setContent {
            val context = LocalContext.current
            val scaled = context.createConfigurationContext(Configuration(LocalConfiguration.current).apply { fontScale = scale })
            CompositionLocalProvider(LocalDensity provides Density(scaled)) {
                expected = with(LocalDensity.current) { ch(20f).toPx() }
                BasicText("0".repeat(20), Modifier.onSizeChanged { measured = it.width }, style = Grid.small, softWrap = false)
            }
        }
        for (s in listOf(1f, 1.15f, 1.3f)) {
            scale = s
            compose.waitForIdle()
            // Per character, within Robolectric's rounding of each advance to a whole pixel.
            assertEquals("at ×$s", expected / 20, measured / 20f, 0.6f)
        }
    }

    /** Under LIVE, a row's status word is in the error colour when it failed, else in the label's. */
    @Test
    @Config(qualifiers = "w360dp-h1000dp-xhdpi")
    fun aFailedRowsStatusWordIsInTheErrorColour() {
        // After READ RECORD failed, and the READ BINARY after it.
        val at = Demo.stillAt(Scene.LIVE) + 3_350
        show(Face(Demo.model(Scene.LIVE, at), at, height = 960.dp))
        fun colour(text: String) = layoutOf(placed(text).first()).layoutInput.style.color
        assertEquals(Plate.Dark.glass.error, colour("6A 83"))
        assertEquals(Plate.Dark.glass.label, colour("90 00"))
    }

    /** Once the card left, the exchange is drawn dimmed, from the first frame. */
    @Test
    fun theExchangeIsDimmedOnceTheCardLeft() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        // The whole screen, cut to the name, right after the change: a node's own capture comes out blank under a layer's alpha.
        fun brightest(): Int {
            val name = placed("VERIFY").single().boundsInRoot
            val pixels = compose.onRoot().captureToImage().toPixelMap()
            var max = 0
            for (x in name.left.toInt() until name.right.toInt()) for (y in name.top.toInt() until name.bottom.toInt()) {
                val c = pixels[x, y]
                max = maxOf(max, ((c.red + c.green + c.blue) * 255).toInt())
            }
            return max
        }
        show(Face(live, at))
        val there = brightest()
        face = Face(live.copy(reader = live.reader.copy(card = CardState.Looking(at - 1_000))), at)
        compose.waitForIdle()
        val gone = brightest()
        assertTrue("$gone against $there", gone < there * 0.75)
        // Drawn all the same, not lost to a new layer.
        assertTrue("$gone against $there", gone > there * 0.25)
        // Dimmed as one picture, the badge's dark words come down to the display's ground, as
        // the rest does; dimmed drawing by drawing, its fill showed through them.
        val badge = placed("VERIFIES A PIN").single().boundsInRoot
        val pixels = compose.onRoot().captureToImage().toPixelMap()
        fun sum(x: Int, y: Int) = pixels[x, y].let { ((it.red + it.green + it.blue) * 255).toInt() }
        var words = Int.MAX_VALUE
        var fill = 0
        for (x in badge.left.toInt() until badge.right.toInt()) for (y in badge.top.toInt() until badge.bottom.toInt()) {
            words = minOf(words, sum(x, y))
            fill = maxOf(fill, sum(x, y))
        }
        val ground = sum(badge.right.toInt() + 30, badge.center.y.toInt())
        assertTrue("words $words, fill $fill, ground $ground", words - ground < (fill - ground) * 0.15)
    }

    /** O: on a short display, as with system bars, the status word and its meaning show without scrolling. */
    @Test
    @Config(qualifiers = "w360dp-h668dp-xhdpi")
    fun theStatusWordShowsOnAShortDisplay() {
        val at = Demo.stillAt(Scene.LIVE)
        show(Face(Demo.model(Scene.LIVE, at), at))
        val display = compose.onNode(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNode().let { it.positionInRoot.y + it.size.height }
        val outcome = compose.onAllNodesWithText("SUCCESS", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        assertTrue("ends at ${outcome.positionInRoot.y + outcome.size.height}, past $display", outcome.positionInRoot.y + outcome.size.height <= display + 0.5f)
    }

    /**
     * O: on a short display, PLACE THE CARD says what to do before the arrow to an antenna above
     * the display, without scrolling.
     */
    @Test
    @Config(qualifiers = "w360dp-h668dp-xhdpi")
    fun theSentenceComesBeforeTheArrowOnAShortDisplay() {
        val at = Demo.stillAt(Scene.FIRST)
        show(Face(Demo.model(Scene.FIRST, at), at))
        val display = compose.onNode(hasScrollAction(), useUnmergedTree = true).fetchSemanticsNode().let { it.positionInRoot.y + it.size.height }
        val text = compose.onAllNodesWithText("Lay the card flat", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        // Its first sentence at least, as long as the title's.
        val lines = layoutOf(text).let { l -> (0 until l.lineCount).first { l.getLineEnd(it) >= text.config[SemanticsProperties.Text].single().text.indexOf('.') } + 1 }
        val shown = text.positionInRoot.y + layoutOf(text).getLineBottom(lines - 1)
        assertTrue("its first sentence ends at $shown, past $display", shown <= display + 0.5f)
        assertTrue(text.positionInRoot.y < placed("ANTENNA ABOVE").single().positionInRoot.y)
    }

    /** A value whose widest group doesn't fit beside its key goes under it, rather than break a byte. */
    @Test
    fun aGroupOfBytesIsNeverBroken() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        val data = Hex.parse("41 50 44 55")
        val info = Hex.parse("00 81 71")
        val facts = CardFacts(Tech.B, Hex.parse("A1 23 45 67"), applicationData = data, protocolInfo = info)
        val card = CardState.InPlace(CardInfo(facts, Pcsc.atrTypeB(data, info), Demo.limits), at - 5_000)
        show(Face(live.copy(reader = live.reader.copy(card = card)), at, View.CARD))
        for (scale in listOf(1f, 1.3f, 1.5f, 2f)) {
            face = Face(live.copy(reader = live.reader.copy(card = card)), at, View.CARD, fontScale = scale)
            compose.waitForIdle()
            val node = compose.onAllNodesWithText("41\u00A050\u00A044\u00A055", useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
            val layout = layoutOf(node)
            val text = layout.layoutInput.text.text
            for (line in 1 until layout.lineCount) {
                val start = layout.getLineStart(line)
                assertTrue("at ×$scale, line $line starts inside a group: $text", text[start - 1] == ' ')
            }
            assertEquals("at ×$scale", 1, layout.lineCount)
        }
    }

    /** A PC's name too long for two thirds of the row has the row, its value under it. */
    @Test
    fun aLongPcsNameHasTheRow() {
        val at = Demo.stillAt(Scene.PCS)
        val pcs = Demo.model(Scene.PCS, at)
        val name = "WORKSTATION-OF-THE-SMARTCARD-LAB"
        show(Face(pcs.copy(link = LinkState.Pairing(listOf(PairedPc(name, 3)))), at))
        val key = placed(name).single()
        assertFalse(layoutOf(key).isLineEllipsized(0))
        val value = compose.onAllNodesWithText("LAST LINKED", substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
        assertTrue("${value.boundsInRoot} under ${key.boundsInRoot}", value.boundsInRoot.top >= key.boundsInRoot.bottom - 0.5f)
    }

    /** On a phone with no NFC, the main key does nothing, and says so. */
    @Test
    fun aKeyThatDoesNothingIsOff() {
        val at = Demo.stillAt(Scene.NFC_OFF)
        val model = Demo.model(Scene.NFC_OFF, at).let { it.copy(reader = it.reader.copy(power = NfcPower.ABSENT)) }
        show(Face(model, at))
        val idle = compose.onNode(hasContentDescription("No NFC: this phone can’t be a reader"), useUnmergedTree = true)
        idle.assertIsNotEnabled()
        // It looks off too, dimmed against a key that does something, in the same place.
        val key = idle.fetchSemanticsNode().boundsInRoot
        fun brightest(): Int {
            val pixels = compose.onRoot().captureToImage().toPixelMap()
            var max = 0
            for (x in key.left.toInt() until key.right.toInt()) for (y in key.top.toInt() until key.bottom.toInt()) {
                val c = pixels[x, y]
                max = maxOf(max, ((c.red + c.green + c.blue) * 255).toInt())
            }
            return max
        }
        val off = brightest()
        face = Face(Demo.model(Scene.NFC_OFF, at), at)
        compose.waitForIdle()
        val live = brightest()
        assertTrue("$off against $live", off < live * 0.75)
    }

    /** A fault's title wraps beside its badge rather than be cut. */
    @Test
    fun aFaultsTitleWrapsBesideItsBadge() {
        val at = Demo.stillAt(Scene.LOST)
        show(Face(Demo.model(Scene.LOST, at), at))
        for (scale in listOf(1f, 1.15f)) {
            face = Face(Demo.model(Scene.LOST, at), at, fontScale = scale)
            compose.waitForIdle()
            val layout = layoutOf(placed("NO ANSWER IN TIME").single())
            for (line in 0 until layout.lineCount) assertFalse("at ×$scale", layout.isLineEllipsized(line))
            // The badge, beside the lamp of the same name.
            assertEquals(2, placed("FAULT").size)
        }
    }

    /** Android's default time keeps the word that tells it from ApduStudio's. */
    @Test
    fun androidsDefaultTimeIsNamedWhole() {
        val at = Demo.stillAt(Scene.LIVE)
        show(Face(Demo.model(Scene.LIVE, at), at, View.PHONE))
        for (scale in listOf(1f, 1.15f, 1.3f)) {
            face = Face(Demo.model(Scene.LIVE, at), at, View.PHONE, fontScale = scale)
            compose.waitForIdle()
            val key = placed("ANDROID’S DEFAULT TIME").single()
            assertFalse("at ×$scale", layoutOf(key).isLineEllipsized(0))
        }
    }

    /** When the phone lost the card, said whole within the display's width, the longest time included. */
    @Test
    fun whenThePhoneLostTheCardFitsTheDisplay() {
        val at = Demo.stillAt(Scene.LOST)
        fun left(scale: Float) = Demo.model(Scene.LOST, at).let { m ->
            val f = m.fault!!
            Face(m.copy(fault = Fault(f.number, f.name, f.command, null, 10_000, f.atMs)), at, fontScale = scale)
        }
        show(left(1f))
        val lines = mutableListOf<Int>()
        for (scale in listOf(1f, 1.15f, 1.3f)) {
            face = left(scale)
            compose.waitForIdle()
            val layout = layoutOf(placed("THE PHONE LOST THE CARD 10.00 S INTO THE COMMAND").single())
            for (line in 0 until layout.lineCount) assertFalse("at ×$scale", layout.isLineEllipsized(line))
            lines += layout.lineCount
        }
        assertTrue("lines at ×1, ×1.15, ×1.3: $lines", lines.all { it <= 2 })
        // With large fonts, listed under what it is.
        face = left(1.5f)
        compose.waitForIdle()
        assertEquals(1, placed("WHAT HAPPENED").size)
        assertEquals(1, placed("THE PHONE LOST THE CARD 10.00 S INTO THE COMMAND").size)
    }

    /** O: on the smallest display at a large font, the longer words before any PC leave the key that pairs whole. */
    @Test
    @Config(qualifiers = "w360dp-h668dp-xhdpi")
    fun thePairKeyStaysWholeOnASmallDisplayAtALargeFont() {
        show(Face(Demo.model(Scene.FIRST, Demo.stillAt(Scene.FIRST)), Demo.stillAt(Scene.FIRST), fontScale = 1.5f))
        for (scene in listOf(Scene.FIRST, Scene.READY)) {
            face = Face(Demo.model(scene, Demo.stillAt(scene)), Demo.stillAt(scene), fontScale = 1.5f)
            compose.waitForIdle()
            val root = compose.onRoot().fetchSemanticsNode().boundsInRoot
            val key = compose.onNode(hasClickAction() and hasContentDescription("Pair with ApduStudio on a PC")).fetchSemanticsNode().boundsInRoot
            assertTrue("$scene: the key ends at ${key.bottom}, past ${root.bottom}", key.bottom <= root.bottom + 0.5f)
        }
    }

    /** O: on the smallest display at a large font, the words for someone new to the app are never cut short. */
    @Test
    @Config(qualifiers = "w360dp-h668dp-xhdpi")
    fun theWordsBeforeAnyPcAreWholeAtALargeFont() {
        show(Face(Demo.model(Scene.FIRST, Demo.stillAt(Scene.FIRST)), Demo.stillAt(Scene.FIRST), fontScale = 1.5f))
        val cases = listOf(
            Triple(Scene.FIRST, null, "ialto.github.io/apdustudio."),
            Triple(Scene.READY, View.LIVE, "can’t pay with it or copy it."),
            Triple(Scene.READY, View.LIVE, "PAIR: THE KEY BELOW"),
            Triple(Scene.PCS, View.HELP, "No ApduStudio yet?"),
        )
        for ((scene, view, words) in cases) {
            face = Face(Demo.model(scene, Demo.stillAt(scene)), Demo.stillAt(scene), view, fontScale = 1.5f)
            compose.waitForIdle()
            val node = compose.onAllNodesWithText(words, substring = true, useUnmergedTree = true).fetchSemanticsNodes().single { it.layoutInfo.isPlaced }
            assertFalse("$scene $view: “$words” is cut short", ellipsized(node))
        }
    }
}
