// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

/** Where Wi-Fi's low latency stands, as the PHONE view says it. */
enum class LowLatency {
    /** Not asked: no PC linked, or the app off the screen. */
    OFF,

    /** Asked of Android, which took the request. */
    ASKED,

    /** Asked, and Android refused. */
    REFUSED,

    /** Android gives no way to ask: no Wi-Fi on this phone. */
    NOT_GIVEN,
}

/** Android's low-latency Wi-Fi lock, behind a port the tests replace. */
interface LatencyLock {
    fun acquire()

    fun release()
}

/**
 * Wi-Fi's low latency (`WifiManager.WIFI_MODE_FULL_LOW_LATENCY`), asked of Android while a PC is
 * linked and the app is on the screen, and given back as soon as either ends: Stop, the link's
 * end, the app leaving the screen, the screen going off. Android applies it only on a Wi-Fi
 * network, with the screen on and the app in front, and only as far as the phone's Wi-Fi can,
 * which it doesn't say: [state] is what the app asked and Android answered, not what the radio
 * does. [lock] is null where Android gives none.
 */
class WifiLatency(private val lock: LatencyLock?) {
    private val _state = MutableStateFlow(LowLatency.OFF)
    val state: StateFlow<LowLatency> = _state.asStateFlow()

    /** Asks for low latency when [on], gives it back otherwise. */
    fun want(on: Boolean) {
        if (!on) {
            if (_state.value == LowLatency.ASKED) {
                try {
                    lock?.release()
                } catch (e: RuntimeException) {
                    // Given back all the same: Android drops the lock with the process.
                }
            }
            _state.value = LowLatency.OFF
            return
        }
        if (_state.value == LowLatency.ASKED) return
        _state.value = when (lock) {
            null -> LowLatency.NOT_GIVEN
            else -> try {
                lock.acquire()
                LowLatency.ASKED
            } catch (e: RuntimeException) {
                LowLatency.REFUSED
            }
        }
    }

    /** Asks while [linked] and [onScreen] both hold, and gives it back when either ends. */
    fun follow(scope: CoroutineScope, linked: Flow<Boolean>, onScreen: Flow<Boolean>): Job = scope.launch {
        combine(linked, onScreen) { l, s -> l && s }.distinctUntilChanged().collect(::want)
    }
}
