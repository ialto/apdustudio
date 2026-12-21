// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.feedback

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import com.ialto.apdustudio.nfc.CardEvent

/** Plays the cues of [FeedbackPolicy] on the phone: its tones, its vibrations, its accelerometer. */
class AndroidFeedback(context: Context, private val settings: () -> FeedbackSettings) : SensorEventListener {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val sensors = context.getSystemService(SensorManager::class.java)
    private val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        context.getSystemService(VibratorManager::class.java)?.defaultVibrator
    } else {
        @Suppress("DEPRECATION")
        context.getSystemService(Vibrator::class.java)
    }
    private val main = Handler(Looper.getMainLooper())
    private val stillness = Stillness()

    /** Listens to the accelerometer while the screen is in front. */
    fun resume() {
        sensors?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)?.let {
            sensors.registerListener(this, it, SensorManager.SENSOR_DELAY_NORMAL)
        }
    }

    fun pause() {
        sensors?.unregisterListener(this)
    }

    /** A card came or went; called from any thread. */
    fun card(event: CardEvent) {
        main.post {
            val cue = FeedbackPolicy.forCard(
                event,
                settings(),
                phoneStill = stillness.isStill,
                ringerNormal = audio?.ringerMode == AudioManager.RINGER_MODE_NORMAL,
            )
            if (cue.tones > 0) play(if (event == CardEvent.ARRIVED) Tones.arrival() else Tones.loss())
            if (cue.vibrations > 0) vibrate(cue.vibrations)
        }
    }

    private fun play(pcm: ShortArray) {
        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                        .build(),
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setSampleRate(Tones.SAMPLE_RATE)
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                        .build(),
                )
                .setTransferMode(AudioTrack.MODE_STATIC)
                .setBufferSizeInBytes(pcm.size * 2)
                .build()
        } catch (e: Exception) {
            return
        }
        track.write(pcm, 0, pcm.size)
        track.play()
        main.postDelayed({ track.release() }, pcm.size * 1000L / Tones.SAMPLE_RATE + 200)
    }

    /**
     * One click, or two. A composition plays nothing when one of its primitives isn't supported:
     * the app checks first, and otherwise plays a predefined effect.
     */
    private fun vibrate(count: Int) {
        val v = vibrator ?: return
        if (!v.hasVibrator()) return
        val effect = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            v.areAllPrimitivesSupported(VibrationEffect.Composition.PRIMITIVE_CLICK)
        ) {
            VibrationEffect.startComposition().apply {
                repeat(count) { i -> addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, 0.8f, if (i == 0) 0 else 110) }
            }.compose()
        } else {
            VibrationEffect.createPredefined(if (count == 1) VibrationEffect.EFFECT_CLICK else VibrationEffect.EFFECT_DOUBLE_CLICK)
        }
        v.vibrate(effect)
    }

    override fun onSensorChanged(event: SensorEvent) {
        stillness.add(SystemClock.elapsedRealtime(), event.values[0], event.values[1], event.values[2])
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
}
