// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

import android.Manifest
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.nfc.NfcAdapter
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.DisplayMetrics
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.VisibleForTesting
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import com.ialto.apdustudio.feedback.AndroidFeedback
import com.ialto.apdustudio.feedback.Prefs
import com.ialto.apdustudio.link.AndroidLocalNetwork
import com.ialto.apdustudio.link.AppLink
import com.ialto.apdustudio.model.DemoFeed
import com.ialto.apdustudio.model.LinkFeed
import com.ialto.apdustudio.model.ReaderFeed
import com.ialto.apdustudio.model.Scene
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.nfc.PhoneInfo
import com.ialto.apdustudio.nfc.Tuning
import com.ialto.apdustudio.ui.About
import com.ialto.apdustudio.ui.CameraScanner
import com.ialto.apdustudio.ui.LocalReducedMotion
import com.ialto.apdustudio.ui.LocalScreen
import com.ialto.apdustudio.ui.ReaderApp
import com.ialto.apdustudio.ui.plateBars
import kotlinx.coroutines.launch

/**
 * The reader: reader mode while the screen is in front, the faceplate, the sound and the
 * vibration. The app sends the card nothing of its own; with no PC linked, it sends nothing.
 * The card's side lives in [AppLink]'s engine, which outlives the screen.
 */
class MainActivity : ComponentActivity() {
    private lateinit var prefs: Prefs
    private lateinit var feedback: AndroidFeedback
    private var live: LinkFeed? = null

    /** What to do once the camera is granted. */
    private var cameraReady: (() -> Unit)? = null

    private val localNetworkRequest = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        AppLink.get(this).localNetwork.answered(granted)
    }

    private val cameraRequest = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val ready = cameraReady
        cameraReady = null
        if (granted) ready?.invoke() else live?.noCamera()
    }

    /** The camera is asked for only when the person scans. */
    private val scanner = object : CameraScanner() {
        override fun prepare(ready: () -> Unit) {
            if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                ready()
            } else {
                cameraReady = ready
                cameraRequest.launch(Manifest.permission.CAMERA)
            }
        }
    }

    private val nfcState = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (live != null) AppLink.get(this@MainActivity).reader.powerChanged()
        }
    }

    /** Reader mode, and "ready" for the PC, only while the person sees the app. */
    @VisibleForTesting
    internal val onScreen = OnScreen(
        interactive = { getSystemService(PowerManager::class.java).isInteractive },
        locked = { getSystemService(KeyguardManager::class.java).isKeyguardLocked },
        told = { on ->
            if (live != null) AppLink.get(this).reader.let { if (on) it.resumed() else it.paused() }
        },
    )

    /** The screen going on or off, and the unlock, which Android doesn't always follow with a resume. */
    private val screenState = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = onScreen.check()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        prefs = Prefs(this)
        plateBars(prefs.theme.value.dark(systemDark()))
        super.onCreate(savedInstanceState)
        feedback = AndroidFeedback(this) { prefs.feedback.value }

        val demo = if (BuildConfig.DEBUG) intent.getStringExtra(EXTRA_DEMO)?.let { name -> Scene.entries.firstOrNull { it.name.equals(name, ignoreCase = true) } } else null
        val feed: ReaderFeed = if (demo != null) {
            DemoFeed(demo, lifecycleScope, SystemClock::elapsedRealtime)
        } else {
            if (BuildConfig.DEBUG) AppLink.tune(Tuning.of(intent.intExtra(Tuning.EXTRA_CHECK_MS), intent.intExtra(Tuning.EXTRA_PRESENCE_DELAY_MS)))
            val made = AppLink.get(this)
            lifecycleScope.launch { made.reader.events.collect(feedback::card) }
            LinkFeed(made.reader.status, PhoneInfo.read(this), made.link, lifecycleScope, SystemClock::elapsedRealtime, lowLatency = made.latency.state)
                .also { live = it }
        }

        val reducedMotion = Settings.Global.getFloat(contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        val screen = screenGeometry()

        setContent {
            val theme by prefs.theme.collectAsState()
            val dark = theme.dark(isSystemInDarkTheme())
            // A theme chosen in Settings changes the bars and the window at once, with no new activity:
            // reader mode and the link go on.
            LaunchedEffect(dark) { plateBars(dark) }
            CompositionLocalProvider(LocalReducedMotion provides reducedMotion, LocalScreen provides screen) {
                ReaderApp(
                    feed = feed,
                    settings = prefs.feedback,
                    onSettings = { next -> prefs.update { next } },
                    about = About.ofThisApp(),
                    licences = ::licences,
                    privacy = ::privacy,
                    onNfcSettings = { startActivity(Intent(Settings.ACTION_NFC_SETTINGS)) },
                    onAppSettings = { startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))) },
                    scanner = if (live != null) scanner else null,
                    theme = theme,
                    onTheme = prefs::setTheme,
                )
            }
        }
    }

    override fun onResume() {
        super.onResume()
        receive(nfcState, IntentFilter(NfcAdapter.ACTION_ADAPTER_STATE_CHANGED))
        receive(
            screenState,
            IntentFilter().apply {
                addAction(Intent.ACTION_SCREEN_ON)
                addAction(Intent.ACTION_SCREEN_OFF)
                addAction(Intent.ACTION_USER_PRESENT)
            },
        )
        feedback.resume()
        if (live != null) {
            val made = AppLink.get(this)
            made.localNetwork.asker = { localNetworkRequest.launch(AndroidLocalNetwork.PERMISSION) }
            // Reader mode belongs to the activity on the screen.
            made.nfc.activity = this
        }
        onScreen.resumed()
        live?.resumed()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // The lock screen going away gives the window its focus back.
        onScreen.check()
    }

    override fun onPause() {
        if (live != null) AppLink.get(this).localNetwork.asker = null
        onScreen.paused()
        unregisterReceiver(screenState)
        unregisterReceiver(nfcState)
        feedback.pause()
        super.onPause()
    }

    /**
     * A receiver of the system's protected broadcasts, which only the system may send: exported,
     * since the NFC service (its own uid) and the system UI (USER_PRESENT) send them, not the
     * system server. Not exported, Android 13 and later skip them (only root and the system server
     * reach an unexported receiver), and androidx guards them on Android 8 to 12 with a permission
     * of this app's signature, which those senders don't hold.
     */
    private fun receive(receiver: BroadcastReceiver, filter: IntentFilter) {
        ContextCompat.registerReceiver(this, receiver, filter, ContextCompat.RECEIVER_EXPORTED)
    }

    override fun onDestroy() {
        if (live != null) AppLink.get(this).nfc.let { if (it.activity === this) it.activity = null }
        super.onDestroy()
    }

    /** Whether the system's theme is dark. */
    private fun systemDark() = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    /** The whole screen's size and density, for the card's mark over the antenna. */
    private fun screenGeometry(): ScreenGeometry {
        val metrics = resources.displayMetrics
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bounds = windowManager.maximumWindowMetrics.bounds
            ScreenGeometry(bounds.width(), bounds.height(), metrics.xdpi, metrics.ydpi)
        } else {
            val real = DisplayMetrics()
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.getRealMetrics(real)
            ScreenGeometry(real.widthPixels, real.heightPixels, real.xdpi, real.ydpi)
        }
    }

    /** The licences shipped in the app's assets. */
    private fun licences(): List<Pair<String, String>> = listOf(
        "APDUSTUDIO FOR ANDROID: APACHE LICENSE 2.0" to "licences/LICENSE.txt",
        "THE UBUNTU FONTS: UBUNTU FONT LICENCE 1.0" to "licences/UFL.txt",
        "LIBRARIES" to "licences/THIRD-PARTY.txt",
    ).map { (title, path) ->
        title to (try {
            assets.open(path).bufferedReader().use { it.readText() }
        } catch (e: java.io.IOException) {
            "Missing from this build: $path"
        })
    }

    /** The privacy policy shipped in the app's assets, docs/privacy.md. */
    private fun privacy(): String = try {
        assets.open("docs/privacy.md").bufferedReader().use { it.readText() }
    } catch (e: java.io.IOException) {
        "Missing from this build: docs/privacy.md. The policy is at https://github.com/ialto/apdustudio/blob/main/docs/privacy.md."
    }

    companion object {
        /** A debug build started with this extra plays a scene of the faceplate: live, hold, lost, place, probe, pair, nfc_off. */
        const val EXTRA_DEMO = "demo"

        /** An `--ei` extra, null when not given. */
        private fun Intent.intExtra(name: String): Int? = if (hasExtra(name)) getIntExtra(name, 0) else null
    }
}
