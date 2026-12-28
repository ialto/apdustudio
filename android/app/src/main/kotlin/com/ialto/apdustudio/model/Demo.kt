// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.LowLatency
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import com.ialto.apdustudio.link.Told
import com.ialto.apdustudio.nfc.Antenna
import com.ialto.apdustudio.nfc.CardFacts
import com.ialto.apdustudio.nfc.CardInfo
import com.ialto.apdustudio.nfc.CardState
import com.ialto.apdustudio.nfc.FrameLimits
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.NfcLimits
import com.ialto.apdustudio.nfc.NfcPower
import com.ialto.apdustudio.nfc.NfcStack
import com.ialto.apdustudio.nfc.Pcsc
import com.ialto.apdustudio.nfc.PhoneInfo
import com.ialto.apdustudio.nfc.ReaderStatus
import com.ialto.apdustudio.nfc.Served
import com.ialto.apdustudio.nfc.UltralightType
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * The states of the approved mockup, NFC turned off, and pairing: the PCs kept ([PCS]), the
 * value to compare once a code is scanned ([PAIR]), forgetting a PC, linking, and the local
 * network refused.
 */
enum class Scene { LIVE, HOLD, LOST, PLACE, PROBE, PAIR, NFC_OFF, PCS, FORGET, LINKING, NO_NETWORK, NFC_V, UNFIT, MEMORY, FIRST, READY }

/**
 * Made-up data for each state of the faceplate, the mockup's: ApduStudio's made-up AID
 * `F0 41 50 44 55 01`, its `DF 20` counter, a made-up card. For the tests, and for a debug build
 * started with the extra `demo` (`adb shell am start -n ... -e demo live`).
 */
object Demo {
    val limits = NfcLimits(maxTransceiveLength = 65_279, extendedApdus = true, defaultTimeoutMs = 618)

    private val historical = Hex.parse("41 50 44 55")

    val card = CardInfo(
        CardFacts(Tech.A, Hex.parse("08 A1 23 45"), atqa = Hex.parse("04 00"), sak = Hex.parse("20"), historical = historical),
        Pcsc.atrTypeA(historical),
        limits,
    )

    /** The transcripts' type B card, but with 2 bytes of application data: no `card` message carries it. */
    val unfit = CardFacts(Tech.B, Hex.parse("1A 2B 3C 4D"), applicationData = Hex.parse("A1 23"), protocolInfo = Hex.parse("00 81 71"))

    /** The vectors' type A storage card, served by Android's MIFARE Ultralight class. */
    val memory = CardFacts(
        Tech.A, Hex.parse("08 B2 34 56 78 9A BC"), atqa = Hex.parse("44 00"), sak = Hex.parse("00"), storage = setOf(StorageClass.MIFARE_ULTRALIGHT),
        served = Served.MIFARE_ULTRALIGHT, ultralight = UltralightType.ULTRALIGHT,
    )

    /** The transcripts' NFC-V storage card. */
    val nfcV = CardFacts(Tech.V, Hex.parse("A1 23 45 67 89 AB 41 F0"), dsfid = Hex.parse("00"), responseFlags = Hex.parse("00"), served = Served.NFC_V)

    /** A storage card in place, with the longest frame of the transcripts' cards. */
    fun storage(facts: CardFacts) = CardInfo(facts, Pcsc.atr(facts), null, FrameLimits(maxFrame = 253, ownTimeoutMs = 618.takeIf { facts.served != Served.NFC_V }))

    /** The Pixel 6's values: what it reports, and the antenna its NFC overlay declares. */
    val phone = PhoneInfo("Google", "Pixel 6", "17", "2026-12-05", NfcStack("ST", "READ FROM THE PHONE’S FILES"), Antenna.Declared(36, 51, 72, 157))

    /** One loop of the commands a script and an agent send, as the mockup plays them. */
    const val LOOP_MS = 7_200L

    /** Demo time starts two loops in, so that the trace and the log have a past. */
    const val START_MS = 2 * LOOP_MS

    private class Step(
        val atMs: Long, val name: String, val reads: Boolean, val does: String?, val origin: String, val ms: Double,
        val command: String, val response: String, val sw: Int, val meaning: String,
    )

    private val steps = listOf(
        Step(0, "SELECT", true, null, "SCRIPT", 18.4, "00 A4 04 00 06 F0 41 50 44 55 01 00", "6F 08 84 06 F0 41 50 44 55 01", 0x9000, "SUCCESS"),
        Step(900, "GET DATA", true, null, "SCRIPT", 6.1, "00 CA DF 20 00", "DF 20 01 2A", 0x9000, "SUCCESS"),
        Step(1700, "READ BINARY", true, null, "SCRIPT", 9.3, "00 B0 00 00 10", "41 50 44 55 20 53 54 55 44 49 4F 20 44 45 4D 4F", 0x9000, "SUCCESS"),
        Step(2700, "VERIFY", false, "VERIFIES A PIN", "AGENT · APPROVED IN THE WINDOW", 11.2, "00 20 00 01 04 31 32 33 34", "", 0x9000, "SUCCESS"),
        Step(3700, "GET DATA", true, null, "AGENT", 6.4, "00 CA DF 20 00", "DF 20 01 2B", 0x9000, "SUCCESS"),
        Step(4600, "READ RECORD", true, null, "AGENT", 7.8, "00 B2 01 0C 00", "", 0x6A83, "RECORD NOT FOUND"),
        Step(5600, "READ BINARY", true, null, "SCRIPT", 431.0, "00 B0 00 00 00 10 00", "", 0x9000, "SUCCESS"),
    )

    /** The 4,096 bytes the long READ BINARY reads: made up, a counting pattern. */
    private val longAnswer = ByteArray(4096) { it.toByte() }

    private fun linkedReader(now: Long, card: CardState = CardState.InPlace(Demo.card, now - 134_000)) =
        ReaderStatus(power = NfcPower.ON, readerMode = true, card = card, limits = limits)

    private val desktop = LinkState.Linked("DESKTOP-1", "WI-FI", 9)

    /** The exchanges answered by [t], and the one running at [t], if any. */
    private fun exchangesAt(t: Long): Pair<List<Exchange>, Running?> {
        val done = mutableListOf<Exchange>()
        var running: Running? = null
        for (loop in 0..t / LOOP_MS) {
            steps.forEachIndexed { k, s ->
                val sent = loop * LOOP_MS + s.atMs
                val number = (loop * steps.size + k + 1).toInt()
                val nanos = (s.ms * 1_000_000).toLong()
                when {
                    sent + nanos / 1_000_000 <= t -> done += Exchange(
                        number, s.name, s.reads, s.does, s.origin, Hex.parse(s.command),
                        if (s.name == "READ BINARY" && s.ms > 100) longAnswer else Hex.parse(s.response),
                        s.sw, s.meaning, s.sw != 0x9000, nanos, sent, ExchangeKey(1, number.toLong()),
                    )
                    sent <= t -> running = Running(number, s.name, s.reads, s.does, s.origin, Hex.parse(s.command), sent, 5_000)
                }
            }
        }
        return done.filter { t - it.sentAtMs <= 60_000 } to running
    }

    /**
     * The scene at [t], in demo time. [holdMs]: how long the long command of [Scene.HOLD] has
     * been running.
     */
    fun model(scene: Scene, t: Long, holdMs: Long = 1_420): ReaderModel =
        scene(scene, t, holdMs).let { if (it.link is LinkState.Linked) it.copy(lowLatency = LowLatency.ASKED) else it }

    /** The scene at [t], before [model] adds what a link brings with it: Wi-Fi's low latency, asked. */
    private fun scene(scene: Scene, t: Long, holdMs: Long): ReaderModel = when (scene) {
        Scene.LIVE -> {
            val (done, running) = exchangesAt(t)
            ReaderModel(linkedReader(t), phone, desktop, done, running)
        }
        Scene.HOLD -> {
            // A long READ BINARY, 16,384 bytes asked, ApduStudio's deadline 3 s.
            val sent = t - holdMs
            val (done, _) = exchangesAt(sent)
            val number = (done.lastOrNull()?.number ?: 0) + 1
            val running = Running(number, "READ BINARY", true, null, "SCRIPT", Hex.parse("00 B0 00 00 00 40 00"), sent, 3_000)
            ReaderModel(linkedReader(t), phone, desktop, done, running)
        }
        Scene.LOST -> {
            val at = t - 500
            val (done, _) = exchangesAt(at - 400)
            val fault = Fault((done.lastOrNull()?.number ?: 0) + 1, "GET DATA", Hex.parse("00 CA DF 20 00"), 300, 310, at)
            val reader = linkedReader(t, CardState.Looking(at)).copy(losses = listOf(at - 41_000, at - 20_000, at))
            ReaderModel(reader, phone, desktop, done, null, fault)
        }
        Scene.PLACE -> ReaderModel(linkedReader(t, CardState.None), phone, desktop)
        Scene.NFC_V -> ReaderModel(linkedReader(t, CardState.InPlace(storage(nfcV), t - 134_000)), phone, desktop)
        Scene.MEMORY -> ReaderModel(linkedReader(t, CardState.InPlace(storage(memory), t - 134_000)), phone, desktop)
        Scene.UNFIT -> ReaderModel(linkedReader(t, CardState.Unfit(unfit, unfit.unfit()!!)), phone, desktop)
        Scene.PROBE -> ReaderModel(linkedReader(t), phone, LinkState.None(lastPc = "DESKTOP-1"))
        // As installed: no PC paired yet, no card found.
        Scene.FIRST -> ReaderModel(linkedReader(t, CardState.None), phone, LinkState.None(lastPc = null))
        // A card laid on a phone that no PC was ever paired with.
        Scene.READY -> ReaderModel(linkedReader(t), phone, LinkState.None(lastPc = null))
        Scene.PAIR -> ReaderModel(
            linkedReader(t, CardState.None),
            phone,
            LinkState.Pairing(pcs(t), comparison = listOf("4F2A 9C1D", "77E0 B315"), stage = PairStage.WAITING),
        )
        Scene.PCS -> ReaderModel(linkedReader(t, CardState.None), phone, LinkState.Pairing(pcs(t)))
        Scene.FORGET -> ReaderModel(linkedReader(t, CardState.None), phone, LinkState.Pairing(pcs(t), forgetting = pcs(t)[1]))
        Scene.LINKING -> ReaderModel(linkedReader(t, CardState.None), phone, LinkState.Linking("DESKTOP-1"))
        Scene.NO_NETWORK -> ReaderModel(
            linkedReader(t, CardState.None),
            phone,
            LinkState.Pairing(pcs(t)),
            notice = LinkFeed.notice(Told.LOCAL_NETWORK),
        )
        Scene.NFC_OFF -> ReaderModel(ReaderStatus(power = NfcPower.OFF, readerMode = false), phone, LinkState.None(lastPc = "DESKTOP-1"))
    }

    /** The PCs this phone paired with: DESKTOP-1 linked two hours ago, LAB-PC three days ago. */
    private fun pcs(t: Long) = listOf(
        PairedPc("DESKTOP-1", 0, key = "5E1F 0A2B 3C4D 6E7F"),
        PairedPc("LAB-PC", 3, key = "C0DE 1234 F00D 5678"),
        PairedPc("BENCH-PC", null, key = "B0A7 4E21 99C3 07D5"),
    )

    /** The time each scene is drawn at in the tests: the live scene just after the VERIFY, RX lit. */
    fun stillAt(scene: Scene): Long = when (scene) {
        Scene.LIVE -> START_MS + 2_850
        Scene.HOLD -> START_MS + 6_600 + 1_420
        Scene.LOST -> START_MS + 4_800
        else -> START_MS + 6_600
    }

    /** The parts of the scene that move while it plays. */
    fun animated(scene: Scene) = scene == Scene.LIVE || scene == Scene.HOLD

    /** How long a scene lasts before the next, in the demo: the PC accepts, the link is made. */
    fun next(scene: Scene): Pair<Long, Scene>? = when (scene) {
        Scene.PAIR -> 6_000L to Scene.PLACE
        Scene.LINKING -> 1_500L to Scene.LIVE
        else -> null
    }
}

/** A feed that plays a scene, for a debug build without a PC: the keys move between scenes. */
class DemoFeed(start: Scene, scope: CoroutineScope, private val clock: () -> Long) : ReaderFeed {
    private val origin = clock() - Demo.stillAt(start)
    private var scene = start
    private var sceneStart = now()
    private val _model = MutableStateFlow(play(start))
    override val model: StateFlow<ReaderModel> = _model.asStateFlow()

    init {
        scope.launch {
            while (isActive) {
                delay(100)
                val next = Demo.next(scene)
                if (next != null && now() - sceneStart >= next.first) show(next.second)
                if (Demo.animated(scene)) _model.value = play(scene)
            }
        }
    }

    /** Demo time, at which the model's times are given. */
    override fun now(): Long = clock() - origin

    /** The long command counts from 0.12 s to 2.92 s, again and again. */
    private fun play(which: Scene) = Demo.model(which, now(), 120 + (now() - sceneStart) % 2_800)

    private fun show(next: Scene) {
        scene = next
        sceneStart = now()
        _model.value = play(next)
    }

    override fun stop() = show(if (scene == Scene.PAIR) Scene.PCS else Scene.PROBE)
    override fun link() = show(Scene.LINKING)
    override fun pair() = show(Scene.PCS)
    override fun scan() = show(Scene.PAIR)
    override fun leavePairing(all: Boolean) = show(if (scene == Scene.FORGET && !all) Scene.PCS else Scene.PROBE)
    override fun askForget(id: String) = show(Scene.FORGET)
    override fun forget() = show(Scene.PCS)
    override fun noCamera(refused: Boolean) = Unit
}
