// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ThemeChoiceTest {
    @Test
    fun systemFollowsTheSystemTheOthersKeepTheirs() {
        assertEquals(true, ThemeChoice.SYSTEM.dark(systemDark = true))
        assertEquals(false, ThemeChoice.SYSTEM.dark(systemDark = false))
        for (system in listOf(true, false)) {
            assertEquals(false, ThemeChoice.LIGHT.dark(system))
            assertEquals(true, ThemeChoice.DARK.dark(system))
        }
    }

    @Test
    fun eachChoiceIsReadBackAsKeptAndAnythingElseIsTheSystems() {
        for (choice in ThemeChoice.entries) assertEquals(choice, ThemeChoice.of(choice.stored))
        assertEquals(listOf("system", "light", "dark"), ThemeChoice.entries.map { it.stored })
        for (other in listOf(null, "", "DARK", "sepia")) assertEquals(ThemeChoice.SYSTEM, ThemeChoice.of(other))
    }
}
