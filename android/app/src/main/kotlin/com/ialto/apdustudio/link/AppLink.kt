// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.util.Log
import androidx.core.content.edit
import com.ialto.apdustudio.BuildConfig
import com.ialto.apdustudio.nfc.AndroidNfc
import com.ialto.apdustudio.nfc.CardCount
import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.Tuning
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import java.io.File

/**
 * The phone's end of the link, one for the app's process: a link outlives its screen, which
 * Android makes again when the theme or the font size changes.
 */
object AppLink {
    private var made: Made? = null

    /** The log tag of a debug build's cards: `adb logcat -s ApduStudioCards`. */
    private const val CARDS = "ApduStudioCards"

    /** A debug build's card checks, from the extras the app was started with; never set in a release. */
    private var tuning: Tuning? = null

    /**
     * A debug build's card checks ([Tuning]): they hold from the link's making, so give them to a
     * process just started (`am start -S`). A release build takes none.
     */
    fun tune(tuning: Tuning) {
        if (!BuildConfig.DEBUG || tuning == (this.tuning ?: Tuning())) return
        if (made != null) {
            Log.i(CARDS, "Card checks not changed: the app was already running. Start it with am start -S.")
        } else {
            this.tuning = tuning
        }
    }

    class Made(val link: PhoneLink, val localNetwork: AndroidLocalNetwork, val reader: CardEngine, val nfc: AndroidNfc, val latency: WifiLatency)

    @Synchronized
    fun get(context: Context): Made = made ?: run {
        val app = context.applicationContext
        val localNetwork = AndroidLocalNetwork(app)
        val identity = lazy { KeystoreIdentity.load() }
        // What nothing foresaw stops the link and says so, rather than Android ending the app.
        var failed: (Throwable) -> Unit = {}
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate + CoroutineExceptionHandler { _, e -> failed(e) })
        val tuning = if (BuildConfig.DEBUG) tuning ?: Tuning() else null
        val nfc = AndroidNfc(app, presenceDelayMs = tuning?.presenceDelayMs)
        val kept = KeptLimits(app)
        // The faceplate's times are elapsedRealtime's, in ms: the engine counts in its nanoseconds.
        // A debug build logs each card that comes and goes, with the counts, and each failed
        // command with the checks after it: adb logcat -s ApduStudioCards.
        val count = tuning?.let(::CardCount)
        val reader = CardEngine(
            scope, nfc, SystemClock::elapsedRealtimeNanos, keptLimits = kept.load(), presenceMs = tuning?.checkMs ?: CardEngine.PRESENCE_MS,
            wary = count?.let { c -> { note -> Log.i(CARDS, c.wary(note)) } },
        )
        if (tuning != null && count != null) {
            Log.i(CARDS, tuning.said)
            reader.attach { message -> count.heard(message)?.let { Log.i(CARDS, it) } }
        }
        scope.launch { reader.limits.collect { it?.let(kept::save) } }
        val link = PhoneLink(
            scope = scope,
            transport = TlsTransport({ identity.value }),
            store = FilePcStore(File(app.filesDir, "pcs.json")),
            self = PhoneSelf(Build.MODEL ?: "", BuildConfig.VERSION_NAME.removeSuffix("-dev"), limits = { reader.limits.value }),
            localNetwork = localNetwork,
            reader = reader,
            monotonic = SystemClock::elapsedRealtime,
            wallClock = System::currentTimeMillis,
        )
        failed = link::failed
        // Wi-Fi's low latency while a PC is linked and the app on the screen (the PHONE view says it).
        val latency = WifiLatency(AndroidLatencyLock.of(app))
        latency.follow(scope, link.phase.map { it is LinkPhase.Linked }, reader.foreground)
        Made(link, localNetwork, reader, nfc, latency).also { made = it }
    }

    /**
     * The phone's limits, kept from the first card that took APDUs, so that each `pair` and
     * `hello` gives them, before any card of this run (phone-link.md §6.1).
     */
    private class KeptLimits(context: Context) {
        private val prefs = context.getSharedPreferences("phone", Context.MODE_PRIVATE)

        fun load(): Limits? {
            val max = prefs.getInt(MAX_COMMAND, 0)
            return if (max >= 4) Limits(max, prefs.getBoolean(EXTENDED, false)) else null
        }

        fun save(limits: Limits) {
            if (limits == load()) return
            prefs.edit {
                putInt(MAX_COMMAND, limits.maxCommand)
                putBoolean(EXTENDED, limits.extended)
            }
        }

        private companion object {
            const val MAX_COMMAND = "max_command"
            const val EXTENDED = "extended"
        }
    }
}
