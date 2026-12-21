// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import org.junit.Assert.assertEquals
import org.junit.Test

class WifiLatencyTest {
    /** A lock that counts, and refuses when told to. */
    private class Lock(var refuse: RuntimeException? = null) : LatencyLock {
        var acquired = 0
        var released = 0

        override fun acquire() {
            refuse?.let { throw it }
            acquired++
        }

        override fun release() {
            released++
        }
    }

    @Test
    fun askedOnceThenGivenBackOnce() {
        val lock = Lock()
        val latency = WifiLatency(lock)
        assertEquals(LowLatency.OFF, latency.state.value)
        latency.want(true)
        latency.want(true)
        assertEquals(LowLatency.ASKED, latency.state.value)
        assertEquals(1, lock.acquired)
        latency.want(false)
        latency.want(false)
        assertEquals(LowLatency.OFF, latency.state.value)
        assertEquals(1, lock.released)
    }

    @Test
    fun aRefusalIsSaidAndAskedAgainNextTime() {
        val lock = Lock(refuse = SecurityException("no WAKE_LOCK"))
        val latency = WifiLatency(lock)
        latency.want(true)
        assertEquals(LowLatency.REFUSED, latency.state.value)
        latency.want(false)
        assertEquals(LowLatency.OFF, latency.state.value)
        assertEquals("nothing to give back", 0, lock.released)
        lock.refuse = null
        latency.want(true)
        assertEquals(LowLatency.ASKED, latency.state.value)
    }

    @Test
    fun withoutALockItSaysAndroidGivesNone() {
        val latency = WifiLatency(null)
        latency.want(true)
        assertEquals(LowLatency.NOT_GIVEN, latency.state.value)
        latency.want(false)
        assertEquals(LowLatency.OFF, latency.state.value)
    }

    @Test
    fun aReleaseThatFailsStillEndsOff() {
        val latency = WifiLatency(
            object : LatencyLock {
                override fun acquire() = Unit
                override fun release() = throw RuntimeException("WifiLock under-locked")
            },
        )
        latency.want(true)
        latency.want(false)
        assertEquals(LowLatency.OFF, latency.state.value)
    }
}
