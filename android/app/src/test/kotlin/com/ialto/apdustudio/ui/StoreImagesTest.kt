// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.R
import com.ialto.apdustudio.model.Demo
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.Review
import com.ialto.apdustudio.model.Scene
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.model.View
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import javax.imageio.ImageIO

/**
 * The images of the app's page on Google Play, drawn as the screens are (ScreensTest), from the
 * demo's made-up card: the phone screenshots, the 512-pixel icon and the 1024 by 500 feature
 * graphic, written to `build/store/images` in fastlane's layout (android/fastlane/README.md).
 * Google Play takes screenshots whose long side is at most twice the short one: the window here
 * is the Pixel 6's width and not quite twice as tall, 1078 by 2155 pixels. The screenshots and the feature
 * graphic are written without an alpha channel, which Google Play refuses in them.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w411dp-h821dp-420dpi")
class StoreImagesTest {
    @get:Rule
    val compose = createComposeRule()

    private val screen = ScreenGeometry(1078, 2155, 420f, 420f)

    private val images = screenshots.resolveSibling("store").resolve("images")

    private class Shot(val name: String, val dark: Boolean, val scene: Scene, val view: View? = null, val review: Review? = null, val at: Long? = null)

    /** LOG held at the demo's still moment, read 2 exchanges later, as ScreensTest has it. */
    private val later = Demo.START_MS + 4_700
    private val held = Review(Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE)).exchanges)

    /** In the order Google Play shows them: the first ones are seen without scrolling. */
    private val shots = listOf(
        Shot("1-live", true, Scene.LIVE),
        Shot("2-log", true, Scene.LIVE, View.LOG, held, later),
        Shot("3-live", false, Scene.LIVE),
        Shot("4-card", true, Scene.LIVE, View.CARD),
        Shot("5-storage-card", true, Scene.NFC_V, View.CARD),
        Shot("6-pair", true, Scene.PAIR),
    )

    @Test
    fun drawsThePhoneScreenshots() {
        var shot by mutableStateOf(shots.first())
        compose.setContent {
            CompositionLocalProvider(
                LocalPlate provides if (shot.dark) Plate.Dark else Plate.Light,
                LocalReducedMotion provides true,
                LocalScreen provides screen,
            ) {
                val s = shot
                val at = s.at ?: Demo.stillAt(s.scene)
                FaceplateScreen(Panel.describe(Demo.model(s.scene, at), s.view, at, s.review), FaceplateActions())
            }
        }
        for (s in shots) {
            shot = s
            compose.waitForIdle()
            val file = images.resolve("phoneScreenshots/${s.name}-${if (s.dark) "dark" else "light"}.png")
            val bitmap = compose.onRoot().capturePng(file, alpha = false)
            assertNoAlpha(file)
            val short = minOf(bitmap.width, bitmap.height)
            val long = maxOf(bitmap.width, bitmap.height)
            assertTrue("${file.name}: $short by $long", short >= 320 && long <= 3840 && long <= 2 * short)
        }
        assertTrue(shots.size in 2..8)
    }

    /** The mark of assets/icon.svg on its square, which Google Play rounds itself. */
    @Test
    fun drawsTheIcon() {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(1f)) {
                Box(Modifier.size(512.dp).background(Color(0xFF0F172A)).testTag("icon")) {
                    Image(painterResource(R.drawable.ic_mark), null, Modifier.fillMaxSize())
                }
            }
        }
        val bitmap = compose.onNodeWithTag("icon").capturePng(images.resolve("icon.png"))
        assertEquals(512 to 512, bitmap.width to bitmap.height)
    }

    /** The name and a display of the faceplate, on its dark plate: 512 by 250 at 2 pixels each. */
    @Test
    fun drawsTheFeatureGraphic() {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(2f), LocalPlate provides Plate.Dark) {
                FeatureGraphic(Modifier.testTag("feature"))
            }
        }
        val file = images.resolve("featureGraphic.png")
        val bitmap = compose.onNodeWithTag("feature").capturePng(file, alpha = false)
        assertNoAlpha(file)
        assertEquals(1024 to 500, bitmap.width to bitmap.height)
    }

    @Composable
    private fun FeatureGraphic(modifier: Modifier) {
        val p = Plate.Dark
        Row(
            modifier.size(512.dp, 250.dp).background(Brush.verticalGradient(listOf(p.plateTop, p.plateBottom))).padding(horizontal = 30.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.width(206.dp)) {
                Image(painterResource(R.drawable.ic_mark), null, Modifier.size(52.dp))
                Spacer(Modifier.height(14.dp))
                BasicText("ApduStudio", style = TextStyle(fontFamily = Fonts.ubuntu, fontWeight = FontWeight.Bold, fontSize = 31.sp, color = p.ink))
                BasicText(
                    "FOR ANDROID",
                    style = TextStyle(fontFamily = Fonts.condensed, fontSize = 12.sp, letterSpacing = 0.32.em, color = p.sub),
                )
                Spacer(Modifier.height(12.dp))
                BasicText(
                    "Your phone as a contactless reader for ApduStudio on your PC",
                    style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 12.5.sp, lineHeight = 17.sp, color = p.sub),
                )
            }
            Spacer(Modifier.width(18.dp))
            Display(Modifier.size(228.dp, 150.dp))
        }
    }

    /** The demo's first exchange, a SELECT of ApduStudio's made-up AID, as LIVE sets it. */
    @Composable
    private fun Display(modifier: Modifier) {
        val g = Plate.Dark.glass
        val shape = RoundedCornerShape(10.dp)
        val glow = Shadow(g.text.copy(alpha = 0.55f), blurRadius = 10f)
        val mono = TextStyle(fontFamily = Fonts.mono, fontSize = 10.5.sp, lineHeight = 15.sp, color = g.text, shadow = glow)
        val label = mono.copy(color = g.label, letterSpacing = 0.1.em, shadow = null)
        Column(
            modifier.clip(shape).background(Brush.verticalGradient(listOf(g.top, g.bottom))).border(1.dp, g.lineStrong, shape).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            Row {
                BasicText("LIVE · #1", style = label, modifier = Modifier.weight(1f))
                BasicText("18.4 MS", style = label)
            }
            Spacer(Modifier.height(4.dp))
            BasicText("SELECT", style = mono.copy(fontWeight = FontWeight.Bold, fontSize = 15.sp, color = g.warm))
            BasicText("> 00 A4 04 00 06 F0 41\n  50 44 55 01 00", style = mono)
            BasicText("< 6F 08 84 06 F0 41 50\n  44 55 01", style = mono)
            BasicText("90 00  SUCCESS", style = mono.copy(fontWeight = FontWeight.Bold))
        }
    }

    private fun assertNoAlpha(file: File) {
        assertFalse("${file.name} has an alpha channel", ImageIO.read(file).colorModel.hasAlpha())
    }
}
