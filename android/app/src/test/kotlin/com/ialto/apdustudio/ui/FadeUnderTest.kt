// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.graphics.Bitmap
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The display's scrolled content clearing the status line (7f3befa): white content over black,
 * scrolled by known amounts, read a pixel's height at a time.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w411dp-h914dp-420dpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FadeUnderTest {
    @get:Rule
    val compose = createComposeRule()

    private val scroll = ScrollState(0)

    private fun show() = compose.setContent {
        Box(Modifier.size(100.dp, 200.dp).background(Color.Black)) {
            Column(Modifier.fillMaxSize().fadeUnder(scroll, gap = 4.dp, height = 14.dp).verticalScroll(scroll)) {
                Box(Modifier.fillMaxWidth().height(1000.dp).background(Color.White))
            }
        }
    }

    private fun scrollTo(dp: Int) {
        val px = with(compose.density) { dp.dp.roundToPx() }
        compose.runOnIdle { runBlocking { scroll.scrollTo(px) } }
        compose.waitForIdle()
    }

    /** How much of the white shows at [dp] under the top, from 0 to 255. */
    private fun Bitmap.at(dp: Float): Int = android.graphics.Color.red(getPixel(width / 2, with(compose.density) { dp.dp.toPx() }.toInt()))

    private fun capture() = compose.onRoot().captureToImage().asAndroidBitmap()

    @Test
    fun atTheTopNothingFades() {
        show()
        val b = capture()
        assertEquals(255, b.at(0.5f))
        assertEquals(255, b.at(9f))
    }

    @Test
    fun scrolledTheContentIsHiddenThenFadesIn() {
        show()
        scrollTo(100)
        val b = capture()
        assertEquals("hidden in the gap", 0f, b.at(0.5f).toFloat(), 8f)
        assertEquals("still hidden at 3.5 dp", 0f, b.at(3.5f).toFloat(), 8f)
        assertEquals("halfway down the fade", 128f, b.at(9f).toFloat(), 24f)
        assertEquals("whole below it", 255, b.at(15f))
    }

    /** The fade grows with the first 14 dp of the scroll: 7 dp in, the gap shows half the content. */
    @Test
    fun theFadeGrowsWithTheScroll() {
        show()
        scrollTo(7)
        assertEquals(128f, capture().at(0.5f).toFloat(), 24f)
    }
}
