// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.feedback

import com.ialto.apdustudio.nfc.CardEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class FeedbackTest {
    private val on = FeedbackSettings()

    @Test
    fun aCardThatComesPlaysOneOfEachInTheHand() {
        assertEquals(Cue(1, 1), FeedbackPolicy.forCard(CardEvent.ARRIVED, on, phoneStill = false, ringerNormal = true))
        assertEquals(Cue(2, 2), FeedbackPolicy.forCard(CardEvent.LOST, on, phoneStill = false, ringerNormal = true))
    }

    @Test
    fun lyingStillTheToneStandsInForTheVibration() {
        assertEquals(Cue(1, 0), FeedbackPolicy.forCard(CardEvent.ARRIVED, on, phoneStill = true, ringerNormal = true))
    }

    @Test
    fun silentAndVibrateModesMuteTheTone() {
        assertEquals(Cue(0, 2), FeedbackPolicy.forCard(CardEvent.LOST, on, phoneStill = false, ringerNormal = false))
    }

    @Test
    fun eachCanBeTurnedOffApart() {
        assertEquals(Cue(0, 1), FeedbackPolicy.forCard(CardEvent.ARRIVED, on.copy(sound = false), false, true))
        assertEquals(Cue(1, 0), FeedbackPolicy.forCard(CardEvent.ARRIVED, on.copy(vibration = false), false, true))
    }

    /** Both off in Settings: nothing plays, and the keys give no touch feedback. */
    @Test
    fun bothOffIsSilent() {
        assertEquals(Cue(0, 0), FeedbackPolicy.forCard(CardEvent.LOST, FeedbackSettings(sound = false, vibration = false), false, true))
        assertTrue(FeedbackPolicy.touch(on))
        assertFalse(FeedbackPolicy.touch(on.copy(vibration = false)))
    }

    @Test
    fun tonesAreShortSoftAndStartAndEndInSilence() {
        val arrival = Tones.arrival()
        assertEquals(Tones.SAMPLE_RATE * 70 / 1000, arrival.size)
        val peak = arrival.maxOf { abs(it.toInt()) }
        assertTrue("soft: a quarter of full scale at most", peak <= Short.MAX_VALUE * Tones.AMPLITUDE + 1)
        assertTrue("loud enough to be heard", peak > Short.MAX_VALUE * Tones.AMPLITUDE * 0.9)
        assertTrue("no click at the start", abs(arrival.first().toInt()) < 50)
        assertTrue("no click at the end", abs(arrival.last().toInt()) < 50)
    }

    @Test
    fun theLossIsTwoTonesWithSilenceBetween() {
        val loss = Tones.loss()
        val one = Tones.SAMPLE_RATE * Tones.TONE_MS / 1000
        val gap = Tones.SAMPLE_RATE * Tones.GAP_MS / 1000
        assertEquals(2 * one + gap, loss.size)
        assertTrue((one until one + gap).all { loss[it].toInt() == 0 })
    }

    @Test
    fun aPhoneLyingStillScreenUpIsStill() {
        val s = Stillness()
        for (t in 0..1_000L step 200) s.add(t, 0.05f, -0.03f, 9.80f + (t % 400) / 4000f)
        assertTrue(s.isStill)
    }

    @Test
    fun aPhoneInTheHandIsntStill() {
        val s = Stillness()
        for (t in 0..1_000L step 200) s.add(t, 0.4f * (t % 400) / 200f, 3.0f, 9.0f)
        assertFalse(s.isStill)
    }

    @Test
    fun aPhoneFlatButMovingIsntStill() {
        val s = Stillness()
        for (t in 0..1_000L step 200) s.add(t, if (t % 400 == 0L) 0.8f else -0.8f, 0f, 9.8f)
        assertFalse(s.isStill)
    }

    @Test
    fun tooFewSamplesSayNothing() {
        val s = Stillness()
        s.add(0, 0f, 0f, 9.8f)
        assertFalse(s.isStill)
    }
}
