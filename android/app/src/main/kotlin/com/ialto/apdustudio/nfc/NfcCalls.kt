// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import kotlinx.coroutines.suspendCancellableCoroutine
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The thread the calls to the NFC service run on, one after the other, never the interface's:
 * the service can hang, and was seen to freeze an app that called it from there. A call its
 * caller gave up on (its deadline passed) keeps its thread, and the next call gets a new one.
 */
class NfcCalls(private val name: String = "nfc") {
    private val lock = Any()
    private var calls: ExecutorService = newCalls()

    /** Runs [work], which may block, on the calls' thread; suspends until it ends, or the caller gives up. */
    suspend fun <T> run(work: () -> T): T = suspendCancellableCoroutine { continuation ->
        val running = synchronized(lock) { calls }
        val done = AtomicBoolean(false)
        try {
            running.execute {
                // Once the caller gave up, the result goes nowhere.
                val result = runCatching(work)
                done.set(true)
                continuation.resumeWith(result)
            }
        } catch (e: RejectedExecutionException) {
            done.set(true)
            continuation.resumeWith(Result.failure(NfcException(NfcFailure.IO, "The NFC calls' thread stopped.")))
        }
        continuation.invokeOnCancellation {
            if (!done.get()) {
                synchronized(lock) {
                    if (calls === running) {
                        calls = newCalls()
                        running.shutdownNow()
                    }
                }
            }
        }
    }

    private fun newCalls(): ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, name).apply { isDaemon = true }
    }
}
