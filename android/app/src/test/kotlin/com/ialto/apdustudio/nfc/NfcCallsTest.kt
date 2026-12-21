// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** The NFC calls' thread, on real threads: a call that hangs costs its thread, never the next call. */
class NfcCallsTest {
    private val calls = NfcCalls("nfc-test")

    @Test
    fun aCallRunsOffTheCallersThreadAndGivesItsResult() = runBlocking {
        val caller = Thread.currentThread()
        val ran = calls.run { Thread.currentThread() }
        assertNotEquals(caller, ran)
        assertEquals("nfc-test", ran.name)
    }

    @Test
    fun aCallsExceptionReachesItsCaller() {
        assertThrows(NfcException::class.java) {
            runBlocking { calls.run { throw NfcException(NfcFailure.TAG_LOST) } }
        }
    }

    @Test
    fun aCallThatHangsIsLeftAndTheNextGetsAThreadOfItsOwn() = runBlocking {
        val release = CountDownLatch(1)
        val hung = CountDownLatch(1)
        var first: Thread? = null
        // The caller gives up, as the engine does past a deadline.
        val given = withTimeoutOrNull(100) {
            calls.run {
                first = Thread.currentThread()
                hung.countDown()
                release.await()
            }
        }
        assertNull(given)
        assertTrue(hung.await(5, TimeUnit.SECONDS))
        val next = calls.run { Thread.currentThread() }
        assertNotEquals(first, next)
        release.countDown()
    }
}
