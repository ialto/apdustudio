// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.feedback

import android.content.Context
import androidx.core.content.edit
import com.ialto.apdustudio.ui.ThemeChoice
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The settings kept between runs: Sound, Vibration and the theme. */
class Prefs(context: Context) {
    private val store = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    private val _feedback = MutableStateFlow(
        FeedbackSettings(
            sound = store.getBoolean(SOUND, true),
            vibration = store.getBoolean(VIBRATION, true),
        ),
    )
    val feedback: StateFlow<FeedbackSettings> = _feedback.asStateFlow()

    private val _theme = MutableStateFlow(ThemeChoice.of(store.getString(THEME, null)))
    val theme: StateFlow<ThemeChoice> = _theme.asStateFlow()

    fun update(change: (FeedbackSettings) -> FeedbackSettings) {
        val next = change(_feedback.value)
        _feedback.value = next
        store.edit {
            putBoolean(SOUND, next.sound)
            putBoolean(VIBRATION, next.vibration)
            // What the faceplate's silence key kept, before it went: gone with it.
            remove(SILENCED)
        }
    }

    fun setTheme(choice: ThemeChoice) {
        _theme.value = choice
        store.edit { putString(THEME, choice.stored) }
    }

    private companion object {
        const val SOUND = "sound"
        const val VIBRATION = "vibration"
        const val SILENCED = "silenced"
        const val THEME = "theme"
    }
}
