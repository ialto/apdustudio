// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.feedback

import com.ialto.apdustudio.nfc.CardEvent
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/** The person's choices, in Settings: Sound and Vibration. */
data class FeedbackSettings(
    val sound: Boolean = true,
    val vibration: Boolean = true,
)

/** What a card that comes or goes plays: so many tones, so many vibrations. */
data class Cue(val tones: Int, val vibrations: Int)

/**
 * Sound and vibration stay discreet: none for each command, none for the keys' sound. A card
 * that comes plays one tone and one vibration, a card lost two of each. A phone lying still on
 * the card would rattle on the table and could move off the card: there, the tone stands in for
 * the vibration. The phone's silent and vibrate modes mute the tone.
 */
object FeedbackPolicy {
    fun forCard(event: CardEvent, settings: FeedbackSettings, phoneStill: Boolean, ringerNormal: Boolean): Cue {
        val count = if (event == CardEvent.ARRIVED) 1 else 2
        val tones = if (settings.sound && ringerNormal) count else 0
        val vibrations = if (settings.vibration && !phoneStill) count else 0
        return Cue(tones, vibrations)
    }

    /** A touch on a key: the system's touch feedback, unless Vibration is off. */
    fun touch(settings: FeedbackSettings): Boolean = settings.vibration
}

/** The tones, made by the app rather than shipped as sound files. */
object Tones {
    const val SAMPLE_RATE = 22_050

    /** Soft: a quarter of full scale. */
    const val AMPLITUDE = 0.25

    /** A short, soft tone: a card came. */
    fun arrival(): ShortArray = tone(ARRIVAL_HZ, TONE_MS)

    /** Two lower tones: the card was lost. */
    fun loss(): ShortArray = tone(LOSS_HZ, TONE_MS) + ShortArray(samples(GAP_MS)) + tone(LOSS_HZ, TONE_MS)

    /** A sine with a raised-cosine rise and fall, so that it starts and ends without a click. */
    fun tone(hz: Double, ms: Int, amplitude: Double = AMPLITUDE): ShortArray {
        val n = samples(ms)
        val edge = samples(EDGE_MS)
        return ShortArray(n) { i ->
            val envelope = when {
                i < edge -> 0.5 - 0.5 * cos(PI * i / edge)
                i >= n - edge -> 0.5 - 0.5 * cos(PI * (n - 1 - i) / edge)
                else -> 1.0
            }
            (sin(2 * PI * hz * i / SAMPLE_RATE) * envelope * amplitude * Short.MAX_VALUE).roundToInt().toShort()
        }
    }

    private fun samples(ms: Int) = SAMPLE_RATE * ms / 1000

    const val ARRIVAL_HZ = 1174.7
    const val LOSS_HZ = 784.0
    const val TONE_MS = 70
    const val GAP_MS = 60
    const val EDGE_MS = 6
}

/**
 * Whether the phone lies still, screen up: from the accelerometer, which needs no permission.
 * Still when, over the last second, each axis moved less than [tolerance] and gravity points
 * out of the back of the phone.
 */
class Stillness(private val windowMs: Long = 1_000, private val tolerance: Float = 0.35f) {
    private class Sample(val atMs: Long, val x: Float, val y: Float, val z: Float)

    private val samples = ArrayDeque<Sample>()

    fun add(atMs: Long, x: Float, y: Float, z: Float) {
        samples.addLast(Sample(atMs, x, y, z))
        while (samples.size > 1 && atMs - samples.first().atMs > windowMs) samples.removeFirst()
    }

    val isStill: Boolean
        get() {
            if (samples.size < 3 || samples.last().atMs - samples.first().atMs < windowMs / 2) return false
            fun range(axis: (Sample) -> Float) = samples.maxOf(axis) - samples.minOf(axis)
            val flat = samples.all { it.z > FLAT_Z && abs(it.x) < FLAT_XY && abs(it.y) < FLAT_XY }
            return flat && range { it.x } < tolerance && range { it.y } < tolerance && range { it.z } < tolerance
        }

    private companion object {
        /** Gravity, 9.81 m/s², mostly along z when the phone lies flat, screen up. */
        const val FLAT_Z = 8.8f
        const val FLAT_XY = 2.5f
    }
}
