// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import androidx.activity.ComponentActivity
import androidx.core.view.WindowCompat
import com.ialto.apdustudio.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SystemBarsTest {
    /** No scrim behind either bar, in gesture or three-button navigation; the icons and the window follow the plate. */
    @Test
    @Suppress("DEPRECATION")
    fun bothBarsStayTransparentTheirIconsFollowThePlate() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        for (dark in listOf(true, false, true)) {
            activity.plateBars(dark)
            val window = activity.window
            assertEquals("navigation bar, dark $dark", Color.TRANSPARENT, window.navigationBarColor)
            assertEquals("status bar, dark $dark", Color.TRANSPARENT, window.statusBarColor)
            assertFalse("no scrim of Android's own either", window.isNavigationBarContrastEnforced)
            val bars = WindowCompat.getInsetsController(window, window.decorView)
            assertEquals(!dark, bars.isAppearanceLightStatusBars)
            assertEquals(!dark, bars.isAppearanceLightNavigationBars)
            assertEquals(activity.getColor(if (dark) R.color.plate_dark else R.color.plate_light), (window.decorView.background as ColorDrawable).color)
        }
    }
}
