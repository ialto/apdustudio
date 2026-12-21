// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.nfc.NfcAdapter
import android.os.Build
import android.os.Looper
import android.os.PowerManager
import android.view.ContextThemeWrapper
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.test.core.app.ApplicationProvider
import com.ialto.apdustudio.feedback.Prefs
import com.ialto.apdustudio.link.AppLink
import com.ialto.apdustudio.ui.Plate
import com.ialto.apdustudio.ui.ThemeChoice
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.util.ReflectionHelpers
import kotlin.math.abs

/**
 * The activity itself, in demo mode, where the demo stands in for the link. The compose rule gives
 * each test its own frame clock and recomposer, so these tests don't rest on the order in which
 * the JVM runs the tests that build an activity.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w411dp-h914dp-420dpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MainActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val app get() = ApplicationProvider.getApplicationContext<android.app.Application>()

    private fun launch(): ActivityController<MainActivity> {
        val intent = Intent(app, MainActivity::class.java).putExtra(MainActivity.EXTRA_DEMO, "live")
        return Robolectric.buildActivity(MainActivity::class.java, intent).setup().also { compose.waitForIdle() }
    }

    /** Turns the phone's own theme to night or to day, as its settings or a sunset do. */
    private fun ActivityController<MainActivity>.night(on: Boolean) {
        val config = Configuration(get().resources.configuration)
        val night = if (on) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
        config.uiMode = (config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
        configurationChange(config)
        compose.waitForIdle()
    }

    /**
     * The phone's theme changing keeps the activity, never paused: reader mode, which a pause
     * ends, goes on, and the PC hears of no card out. The plate, on SYSTEM, follows the phone in
     * place.
     */
    @Test
    fun thePhonesThemeChangingKeepsTheActivityRunning() {
        val controller = launch()
        val activity = controller.get()
        val events = mutableListOf<Lifecycle.Event>()
        activity.lifecycle.addObserver(LifecycleEventObserver { _, event -> events += event })
        // Adding the observer replays the events up to the present state.
        events.clear()
        for (night in listOf(true, false)) {
            controller.night(night)
            assertSame("the same activity", activity, controller.get())
            val plate = activity.getColor(if (night) R.color.plate_dark else R.color.plate_light)
            assertEquals("the window behind the plate, night $night", plate, (activity.window.decorView.background as ColorDrawable).color)
        }
        assertEquals(emptyList<Lifecycle.Event>(), events)
    }

    /**
     * The text keeps the ink of the plate it is on through a night and back: LIGHT keeps the
     * aluminium's dark ink, SYSTEM takes the slate's light ink at night and gives it back by day.
     * (Android's forced dark, which once left the ink pale by day on a phone, isn't drawn here:
     * [theWindowNeverTakesForcedDark] keeps it off.)
     */
    @Test
    fun theTextKeepsItsPlatesInkThroughANight() {
        for (theme in listOf(ThemeChoice.LIGHT, ThemeChoice.SYSTEM)) {
            Prefs(app).setTheme(theme)
            val controller = launch()
            assertInks(theme, night = false)
            for (night in listOf(true, false)) {
                controller.night(night)
                assertInks(theme, night)
            }
            controller.pause().stop().destroy()
        }
    }

    /**
     * The system's broadcasts the activity hears reach it, on each side of Android 13: with no
     * permission, and exported, as a plain registration is before 13. Not exported, Android skips
     * what the NFC service and the system UI send, and androidx guards a receiver before 13 with a
     * permission of this app's signature, which they don't hold.
     */
    @Test
    fun theSystemsBroadcastsAreHeardFromTheirSenders() {
        val system = setOf(NfcAdapter.ACTION_ADAPTER_STATE_CHANGED, Intent.ACTION_SCREEN_ON, Intent.ACTION_SCREEN_OFF, Intent.ACTION_USER_PRESENT)
        for (sdk in listOf(29, 30, 32, Build.VERSION.SDK_INT)) {
            val intent = Intent(app, MainActivity::class.java).putExtra(MainActivity.EXTRA_DEMO, "live")
            val controller = Robolectric.buildActivity(MainActivity::class.java, intent).create().start().postCreate(null)
            // androidx chooses its way by the version it runs on: the resume registers the receivers.
            val real = Build.VERSION.SDK_INT
            ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", sdk)
            try {
                controller.resume()
            } finally {
                ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", real)
            }
            val activity = controller.get()
            val heard = shadowOf(app).registeredReceivers.filter { it.context === activity.baseContext }
            val actions = heard.flatMap { w -> (0 until w.intentFilter.countActions()).map { w.intentFilter.getAction(it) to w } }.toMap()
            assertEquals("API $sdk", system, actions.keys)
            for ((action, w) in actions) {
                assertEquals("API $sdk, $action: no permission", null, w.broadcastPermission)
                assertEquals("API $sdk, $action: not 'not exported'", 0, w.flags and Context.RECEIVER_NOT_EXPORTED)
                if (sdk >= 33) {
                    assertTrue("API $sdk, $action: exported", w.flags and Context.RECEIVER_EXPORTED != 0)
                } else {
                    assertEquals("API $sdk, $action: a plain registration", 0, w.flags)
                }
            }
            controller.pause().stop().destroy()
        }
    }

    /**
     * On the screen, for the reader and the PC: not asleep behind the lock screen, nor awake and
     * still locked; the unlock puts the app there, through the window's focus or USER_PRESENT; a
     * pause, or the screen going off, takes it away.
     */
    @Test
    fun onTheScreenFollowsTheLockTheFocusAndThePause() {
        val intent = Intent(app, MainActivity::class.java).putExtra(MainActivity.EXTRA_DEMO, "live")
        val controller = Robolectric.buildActivity(MainActivity::class.java, intent).create().start()
        val activity = controller.get()
        val power = shadowOf(activity.getSystemService(PowerManager::class.java))
        val keyguard = shadowOf(activity.getSystemService(KeyguardManager::class.java))
        power.setIsInteractive(false)
        keyguard.setKeyguardLocked(true)
        controller.postCreate(null).resume().visible()
        compose.waitForIdle()
        val screen = activity.onScreen
        assertFalse("asleep behind the lock screen", screen.now)

        power.setIsInteractive(true)
        broadcast(Intent.ACTION_SCREEN_ON)
        assertFalse("awake, still locked", screen.now)

        keyguard.setKeyguardLocked(false)
        controller.windowFocusChanged(true)
        assertTrue("unlocked: the window's focus came back", screen.now)

        controller.pause()
        assertFalse("paused", screen.now)
        controller.resume()
        assertTrue("resumed, unlocked", screen.now)

        keyguard.setKeyguardLocked(true)
        power.setIsInteractive(false)
        broadcast(Intent.ACTION_SCREEN_OFF)
        assertFalse("the screen off", screen.now)

        power.setIsInteractive(true)
        keyguard.setKeyguardLocked(false)
        broadcast(Intent.ACTION_USER_PRESENT)
        assertTrue("unlocked: USER_PRESENT", screen.now)
    }

    /**
     * Live, with no demo, the screen's state reaches the card engine: it is in front only while
     * the app is resumed, the screen on and the phone unlocked.
     */
    @Test
    fun theScreensStateReachesTheCardEngine() {
        val controller = Robolectric.buildActivity(MainActivity::class.java, Intent(app, MainActivity::class.java)).create().start()
        val activity = controller.get()
        val power = shadowOf(activity.getSystemService(PowerManager::class.java))
        val keyguard = shadowOf(activity.getSystemService(KeyguardManager::class.java))
        power.setIsInteractive(true)
        keyguard.setKeyguardLocked(true)
        controller.postCreate(null).resume().visible()
        compose.waitForIdle()
        val engine = AppLink.get(app).reader
        assertFalse("awake, still locked", engine.foreground.value)

        keyguard.setKeyguardLocked(false)
        controller.windowFocusChanged(true)
        assertTrue("unlocked", engine.foreground.value)

        controller.pause()
        assertFalse("paused", engine.foreground.value)
        controller.resume()
        assertTrue("resumed", engine.foreground.value)

        power.setIsInteractive(false)
        broadcast(Intent.ACTION_SCREEN_OFF)
        assertFalse("the screen off", engine.foreground.value)

        controller.pause().stop().destroy()
    }

    private fun broadcast(action: String) {
        app.sendBroadcast(Intent(action))
        shadowOf(Looper.getMainLooper()).idle()
    }

    /** Forced dark stays off for the window, by day and by night: the app draws its own dark plate. */
    @Test
    fun theWindowNeverTakesForcedDark() {
        for (night in listOf(false, true)) {
            val config = Configuration(app.resources.configuration)
            config.uiMode = (config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or
                if (night) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            val themed = ContextThemeWrapper(app.createConfigurationContext(config), R.style.Theme_ApduStudio)
            val attrs = themed.obtainStyledAttributes(intArrayOf(android.R.attr.forceDarkAllowed))
            try {
                assertTrue("night $night: the theme says so", attrs.hasValue(0))
                assertFalse("night $night", attrs.getBoolean(0, true))
            } finally {
                attrs.recycle()
            }
        }
    }

    private fun assertInks(theme: ThemeChoice, night: Boolean) {
        val plate = if (theme.dark(night)) Plate.Dark else Plate.Light
        for (text in listOf("APDUSTUDIO", "CARD IN PLACE")) assertInk("$text, $theme, night $night", plate.ink.toArgb(), text)
    }

    /** The text's strongest ink: the pixel farthest from the plate around it. */
    private fun assertInk(what: String, expected: Int, text: String) {
        val bitmap = compose.onNodeWithText(text, useUnmergedTree = true).captureToImage().asAndroidBitmap()
        val plate = bitmap.getPixel(0, 0)
        var ink = plate
        var far = -1
        for (y in 0 until bitmap.height) {
            for (x in 0 until bitmap.width) {
                val c = bitmap.getPixel(x, y)
                val d = abs(Color.red(c) - Color.red(plate)) + abs(Color.green(c) - Color.green(plate)) + abs(Color.blue(c) - Color.blue(plate))
                if (d > far) {
                    far = d
                    ink = c
                }
            }
        }
        val off = abs(Color.red(ink) - Color.red(expected)) + abs(Color.green(ink) - Color.green(expected)) + abs(Color.blue(ink) - Color.blue(expected))
        assertTrue("$what: ink ${Integer.toHexString(ink)}, expected ${Integer.toHexString(expected)}", off <= 36)
    }
}
