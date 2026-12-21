// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import kotlinx.coroutines.CompletableDeferred

/**
 * Android's local network permission (phone-link.md §3.1): from Android 17 (API 37), an app
 * that targets it needs `ACCESS_LOCAL_NETWORK` to reach an address on the local network. Before,
 * there is nothing to ask. The screen in front asks, through [asker].
 */
class AndroidLocalNetwork(private val context: Context) : LocalNetwork {
    /** Shows Android's question; the answer comes to [answered]. Null while no screen is in front. */
    @Volatile
    var asker: (() -> Unit)? = null

    private var pending: CompletableDeferred<Boolean>? = null

    override suspend fun allowed(ask: Boolean): Boolean {
        if (Build.VERSION.SDK_INT < API_37 || granted()) return true
        val show = asker
        if (!ask || show == null) return false
        val answer = CompletableDeferred<Boolean>()
        pending?.complete(false)
        pending = answer
        show()
        return answer.await()
    }

    /** The person answered Android's question. */
    fun answered(granted: Boolean) {
        pending?.complete(granted)
        pending = null
    }

    private fun granted() = context.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED

    companion object {
        const val PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"
        private const val API_37 = 37
    }
}
