// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

/**
 * Whether the app is on the screen the person sees, for the reader and the PC: the activity
 * resumed, the screen on, and no lock screen over it. Android may resume an activity behind the
 * lock screen with the screen off (an `am start`, a notification's intent), where the phone sees
 * no card: the PC mustn't hear that the reader is ready then. [told] hears each change, once.
 */
class OnScreen(private val interactive: () -> Boolean, private val locked: () -> Boolean, private val told: (Boolean) -> Unit) {
    private var resumed = false
    private var said = false

    /** What [told] last heard. */
    val now: Boolean get() = said

    fun resumed() {
        resumed = true
        check()
    }

    fun paused() {
        resumed = false
        check()
    }

    /** The screen went on or off, the lock screen went, or the window gained or lost focus. */
    fun check() {
        val now = resumed && interactive() && !locked()
        if (now != said) {
            said = now
            told(now)
        }
    }
}
