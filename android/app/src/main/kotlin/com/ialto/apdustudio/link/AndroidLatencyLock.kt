// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import android.content.Context
import android.net.wifi.WifiManager

/**
 * Android's low-latency Wi-Fi lock (API 29), which needs `WAKE_LOCK`, a permission granted at
 * install. It isn't counted: one release gives it back, however often it was asked.
 */
class AndroidLatencyLock private constructor(private val lock: WifiManager.WifiLock) : LatencyLock {
    override fun acquire() = lock.acquire()

    override fun release() {
        if (lock.isHeld) lock.release()
    }

    companion object {
        /** The lock, from the application's WifiManager; null on a phone without Wi-Fi. */
        fun of(context: Context): AndroidLatencyLock? = context.applicationContext.getSystemService(WifiManager::class.java)
            ?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "ApduStudio:link")
            ?.apply { setReferenceCounted(false) }
            ?.let(::AndroidLatencyLock)
    }
}
