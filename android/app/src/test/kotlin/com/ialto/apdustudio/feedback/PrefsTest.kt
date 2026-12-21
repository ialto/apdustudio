// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.feedback

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import com.ialto.apdustudio.ui.ThemeChoice
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PrefsTest {
    private val context = ApplicationProvider.getApplicationContext<Context>()

    @Test
    fun theThemeIsTheSystemsUntilChosen() {
        assertEquals(ThemeChoice.SYSTEM, Prefs(context).theme.value)
    }

    @Test
    fun theChosenThemeIsKeptBetweenRuns() {
        Prefs(context).setTheme(ThemeChoice.DARK)
        assertEquals(ThemeChoice.DARK, Prefs(context).theme.value)
        Prefs(context).setTheme(ThemeChoice.LIGHT)
        assertEquals(ThemeChoice.LIGHT, Prefs(context).theme.value)
    }

    @Test
    fun soundAndVibrationLeaveTheThemeAlone() {
        val prefs = Prefs(context)
        prefs.setTheme(ThemeChoice.DARK)
        prefs.update { it.copy(sound = false) }
        assertEquals(ThemeChoice.DARK, prefs.theme.value)
        assertEquals(ThemeChoice.DARK, Prefs(context).theme.value)
        assertEquals(false, Prefs(context).feedback.value.sound)
    }
}
