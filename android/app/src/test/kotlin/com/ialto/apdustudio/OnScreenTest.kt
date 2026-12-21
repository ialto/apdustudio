// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

import org.junit.Assert.assertEquals
import org.junit.Test

class OnScreenTest {
    private var interactive = true
    private var locked = false
    private val told = mutableListOf<Boolean>()
    private val screen = OnScreen({ interactive }, { locked }, { told += it })

    @Test
    fun resumedAndUnlockedIsOnTheScreen() {
        screen.resumed()
        screen.check()
        screen.paused()
        assertEquals(listOf(true, false), told)
    }

    /** Brought forward behind the lock screen, the screen asleep: nothing until the person unlocks. */
    @Test
    fun behindTheLockScreenWaitsForTheUnlock() {
        interactive = false
        locked = true
        screen.resumed()
        assertEquals(emptyList<Boolean>(), told)
        interactive = true
        screen.check()
        assertEquals("the screen on, still locked", emptyList<Boolean>(), told)
        locked = false
        screen.check()
        assertEquals(listOf(true), told)
    }

    /** Paused before the unlock: nothing was said, so nothing to take back. */
    @Test
    fun pausedBehindTheLockScreenSaysNothing() {
        locked = true
        screen.resumed()
        screen.paused()
        locked = false
        screen.check()
        assertEquals(emptyList<Boolean>(), told)
    }

    /** The screen going off while resumed, without a pause yet, takes "on the screen" back. */
    @Test
    fun theScreenGoingOffTakesItBack() {
        screen.resumed()
        interactive = false
        screen.check()
        interactive = true
        screen.check()
        assertEquals(listOf(true, false, true), told)
    }
}
