// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.Bye
import com.ialto.apdustudio.link.ByeReason
import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.Command
import com.ialto.apdustudio.link.FakeLocalNetwork
import com.ialto.apdustudio.link.FakeTransport
import com.ialto.apdustudio.link.From
import com.ialto.apdustudio.link.KeptPc
import com.ialto.apdustudio.link.LatencyLock
import com.ialto.apdustudio.link.Limits
import com.ialto.apdustudio.link.LinkPhase
import com.ialto.apdustudio.link.LowLatency
import com.ialto.apdustudio.link.Meaning
import com.ialto.apdustudio.link.MemoryPcStore
import com.ialto.apdustudio.link.Paired
import com.ialto.apdustudio.link.PcHello
import com.ialto.apdustudio.link.PcInfo
import com.ialto.apdustudio.link.PhoneLink
import com.ialto.apdustudio.link.PhoneLinkFiles
import com.ialto.apdustudio.link.PhoneSelf
import com.ialto.apdustudio.link.Show
import com.ialto.apdustudio.link.Told
import com.ialto.apdustudio.link.WifiLatency
import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.FakeNfc
import com.ialto.apdustudio.nfc.FieldCard
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.Will
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime

/** What the faceplate shows of pairing, linking and forgetting, from the link's engine on fakes. */
@OptIn(ExperimentalCoroutinesApi::class)
class LinkFeedTest {
    private val pcFingerprint = PhoneLinkFiles.fingerprint("pc-cert.pem")
    private val transport = FakeTransport(PhoneLinkFiles.fingerprint("phone-cert.pem"))
    private val store = MemoryPcStore()
    private val network = FakeLocalNetwork()
    private val limits = Limits(65_279, true)
    private val lab = KeptPc(PhoneLinkFiles.fingerprint("other-pc-cert.pem"), "LAB-PC", 7816, listOf("192.168.1.30"), WALL - 86_400_000, null)

    private val nfc = FakeNfc()

    private fun TestScope.feed(
        zone: ZoneId = ZoneOffset.UTC,
        wall: () -> Long = { WALL + testScheduler.currentTime },
        latency: WifiLatency? = null,
    ): Triple<LinkFeed, PhoneLink, CardEngine> {
        val engine = CardEngine(backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 }, firstNumber = 1041)
        engine.resumed()
        val link = PhoneLink(
            backgroundScope, transport, store, PhoneSelf("Pixel 6", "0.1.0", limits = { limits }), network,
            engine, { testScheduler.currentTime }, { WALL + testScheduler.currentTime },
        )
        // As AppLink does: low latency while linked and on the screen.
        latency?.follow(backgroundScope, link.phase.map { it is LinkPhase.Linked }, engine.foreground)
        val feed = LinkFeed(
            engine.status, Demo.phone, link, backgroundScope, { testScheduler.currentTime }, wall, { zone },
            latency?.state ?: MutableStateFlow(LowLatency.OFF),
        )
        runCurrent()
        return Triple(feed, link, engine)
    }

    /** Wi-Fi's low latency is asked while linked and on the screen, given back off the screen and at Stop. */
    @Test
    fun lowLatencyIsAskedWhileLinkedOnTheScreen() = runTest {
        var acquired = 0
        var released = 0
        val latency = WifiLatency(
            object : LatencyLock {
                override fun acquire() {
                    acquired++
                }

                override fun release() {
                    released++
                }
            },
        )
        val (feed, link, engine) = feed(latency = latency)
        assertEquals(LowLatency.OFF, feed.model.value.lowLatency)

        val connection = transport.connects()
        feed.pair()
        feed.scanned(CODE)
        runCurrent()
        assertEquals("pairing asks nothing", 0, acquired)
        connection.pc(Paired(PcInfo(1, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20"))))
        runCurrent()
        assertTrue(link.phase.value is LinkPhase.Linked)
        assertEquals(LowLatency.ASKED, feed.model.value.lowLatency)
        assertEquals(1, acquired)

        engine.paused()
        runCurrent()
        assertEquals(LowLatency.OFF, feed.model.value.lowLatency)
        assertEquals(1, released)

        engine.resumed()
        runCurrent()
        assertEquals(LowLatency.ASKED, feed.model.value.lowLatency)
        assertEquals(2, acquired)

        link.stop()
        runCurrent()
        assertEquals(LowLatency.OFF, feed.model.value.lowLatency)
        assertEquals(2, released)
    }

    /** A PC's key reads as ApduStudio shows keys: the fingerprint's first eight bytes, in groups of two. */
    @Test
    fun aPcsKeyIsShownAsApduStudioShowsIt() {
        val sha = java.security.MessageDigest.getInstance("SHA-256").digest("test".toByteArray())
        assertEquals("9F86 D081 884C 7D65", lab.copy(fingerprint = Bytes(sha)).key)
    }

    @Test
    fun pcsListsThePcsAndAScanShowsTheValueToCompare() = runTest {
        store.keep(lab)
        val (feed, _) = feed()
        assertEquals(LinkState.None("LAB-PC", lastLinked = false), feed.model.value.link)

        feed.pair()
        runCurrent()
        assertEquals(LinkState.Pairing(listOf(PairedPc("LAB-PC", null, lab.fingerprint.toString(), lab.key))), feed.model.value.link)

        network.granted = false
        feed.scanned(CODE)
        runCurrent()
        val asking = feed.model.value.link as LinkState.Pairing
        assertEquals(listOf("C145 444E", "A191 87A5"), asking.comparison)
        assertEquals(PairStage.LOCAL_NETWORK, asking.stage)

        val connection = transport.connects()
        network.answer(true)
        runCurrent()
        assertEquals(PairStage.WAITING, (feed.model.value.link as LinkState.Pairing).stage)

        connection.pc(Paired(PcInfo(1, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20"))))
        runCurrent()
        assertEquals("DESKTOP-1", (feed.model.value.link as LinkState.Linked).pc)
        assertNull(feed.model.value.notice)
    }

    @Test
    fun aRefusedLocalNetworkLeadsToTheAppsSettingsAndGoesOnReturn() = runTest {
        val (feed, _) = feed()
        feed.pair()
        network.granted = false
        feed.scanned(CODE)
        runCurrent()
        network.answer(false)
        runCurrent()
        val notice = feed.model.value.notice!!
        assertEquals("NO LOCAL NETWORK ACCESS", notice.title)
        assertTrue(notice.settings)
        assertTrue(feed.model.value.link is LinkState.Pairing)
        assertEquals(MainAction.APP_SETTINGS, Panel.describe(feed.model.value, null, 0).main.action)

        feed.resumed()
        runCurrent()
        assertNull(feed.model.value.notice)
        assertEquals(MainAction.SCAN, Panel.describe(feed.model.value, null, 0).main.action)
    }

    @Test
    fun theCameraRefusedSaysWhereToGrantIt() = runTest {
        val (feed, _) = feed()
        feed.pair()
        feed.noCamera()
        runCurrent()
        assertEquals(LinkFeed.NO_CAMERA, feed.model.value.notice)
        feed.noCamera(refused = false)
        runCurrent()
        assertEquals(LinkFeed.CAMERA_FAILED, feed.model.value.notice)
        feed.scanned("not a code")
        runCurrent()
        assertEquals("NOT A PAIRING CODE", feed.model.value.notice!!.title)
    }

    @Test
    fun forgettingAsksThenForgets() = runTest {
        store.keep(lab)
        val (feed, _) = feed()
        feed.pair()
        val id = lab.fingerprint.toString()
        feed.askForget(id)
        runCurrent()
        assertEquals("LAB-PC", (feed.model.value.link as LinkState.Pairing).forgetting!!.name)

        // Back keeps it, and stays in pairing.
        feed.leavePairing()
        runCurrent()
        assertNull((feed.model.value.link as LinkState.Pairing).forgetting)
        assertEquals(listOf(lab), store.all())

        feed.askForget(id)
        feed.forget()
        runCurrent()
        assertTrue(store.all().isEmpty())
        assertEquals(LinkState.Pairing(emptyList()), feed.model.value.link)

        feed.leavePairing()
        runCurrent()
        assertEquals(LinkState.None(null), feed.model.value.link)
    }

    /**
     * PCS while linking shows the list, and the phone goes on linking: leaving it, LINKING still
     * says why. A scan that isn't a code is said on the list only, and goes with it, LINKING
     * keeping its cause; a code that reads stops the linking, to pair.
     */
    @Test
    fun pcsWhileLinkingGoesOnLinking() = runTest {
        store.keep(lab)
        val (feed, link) = feed()
        link.link()
        runCurrent()
        val notReached = LinkState.Linking("LAB-PC", Told.unreachable("LAB-PC").text, "TRYING AGAIN", listen = true)
        assertEquals(notReached, feed.model.value.link)

        feed.pair()
        runCurrent()
        val pairing = feed.model.value.link as LinkState.Pairing
        assertEquals("LAB-PC", pairing.linking)
        assertEquals(listOf("LAB-PC"), pairing.pcs.map { it.name })
        assertNull(feed.model.value.notice)
        assertTrue(link.phase.value is LinkPhase.Linking)
        feed.leavePairing()
        runCurrent()
        assertEquals(notReached, feed.model.value.link)

        feed.pair()
        feed.scanned("https://example.com")
        runCurrent()
        assertEquals("NOT A PAIRING CODE", feed.model.value.notice?.title)
        assertEquals("LAB-PC", (feed.model.value.link as LinkState.Pairing).linking)
        assertEquals(Told.unreachable("LAB-PC"), link.told.value)
        feed.leavePairing()
        runCurrent()
        assertEquals(notReached, feed.model.value.link)

        feed.pair()
        transport.connects()
        feed.scanned(CODE)
        runCurrent()
        assertTrue(link.phase.value is LinkPhase.Pairing)
        assertNull((feed.model.value.link as LinkState.Pairing).linking)
    }

    /** LIVE, while a PC to forget is asked about, leaves pairing at once; the PC stays. */
    @Test
    fun liveLeavesPairingWithAPcToForget() = runTest {
        store.keep(lab)
        val (feed, _) = feed()
        feed.pair()
        feed.askForget(lab.fingerprint.toString())
        runCurrent()
        feed.leavePairing(all = true)
        runCurrent()
        assertEquals(LinkState.None("LAB-PC", lastLinked = false), feed.model.value.link)
        assertEquals(listOf(lab), store.all())
    }

    /**
     * PCS counts days as the phone's calendar does, from the phone's time: linked last night at
     * 23:02 is yesterday at 13:30, this morning is today; a PC paired and never linked has no
     * day of its own (NOT LINKED YET), whenever it was paired.
     */
    @Test
    fun pcsCountDaysOnThePhonesCalendar() = runTest {
        val paris = ZoneId.of("Europe/Paris")
        fun at(day: Int, hour: Int, minute: Int) = ZonedDateTime.of(2026, 12, day, hour, minute, 0, 0, paris).toInstant().toEpochMilli()
        val pc = PhoneLinkFiles.fingerprint("pc-cert.pem")
        store.keep(lab.copy(linkedMs = at(19, 23, 2)))
        store.keep(KeptPc(pc, "DESKTOP-1", 7816, listOf("192.168.1.20"), at(10, 9, 0), at(20, 10, 30)))
        store.keep(KeptPc(Bytes(ByteArray(32) { 7 }), "BENCH", 7816, listOf("192.168.1.40"), at(17, 13, 31), null))
        val (feed, _) = feed(paris, wall = { at(20, 13, 30) })
        feed.pair()
        runCurrent()
        val days = (feed.model.value.link as LinkState.Pairing).pcs.associate { it.name to it.linkedDaysAgo }
        assertEquals(mapOf("LAB-PC" to 1, "DESKTOP-1" to 0, "BENCH" to null), days)
    }

    @Test
    fun backDuringAPairingStopsIt() = runTest {
        val (feed, link) = feed()
        feed.pair()
        transport.connects()
        feed.scanned(CODE)
        runCurrent()
        assertEquals(PairStage.WAITING, (feed.model.value.link as LinkState.Pairing).stage)
        feed.leavePairing()
        runCurrent()
        assertEquals(LinkState.None(null), feed.model.value.link)
        assertNull(link.told.value)
    }

    /** The PC closing the link, the phone links again, and says why in LINKING's title. */
    @Test
    fun linkingAgainAfterTheClosingSaysWhy() = runTest {
        store.keep(lab)
        val (feed, link) = feed()
        val connection = transport.connects()
        link.link()
        runCurrent()
        connection.pc(PcHello(PcInfo(1, "1.5.0", "LAB-PC", 7816, listOf("192.168.1.30"))))
        runCurrent()
        connection.pc(Bye(ByeReason.CLOSING))
        runCurrent()
        assertEquals(LinkState.Linking("LAB-PC", Told.closedBy("LAB-PC").text, "TRYING AGAIN", listen = true), feed.model.value.link)
    }

    /** A card lost during a command, then found again and told: its fault is past, the exchange in the list. */
    @Test
    fun aCardToldAfterItsLossMakesTheFaultPast() = runTest {
        val card = FieldCard.typeA()
        nfc.arrives(card)
        store.keep(lab)
        val (feed, link) = feed()
        advanceTimeBy(CardEngine.SETTLE_MS)
        runCurrent()
        val connection = transport.connects()
        link.link()
        runCurrent()
        connection.pc(PcHello(PcInfo(1, "1.5.0", "LAB-PC", 7816, listOf("192.168.1.30"))))
        runCurrent()
        card.will(Will("lose", us = 3_000))
        connection.pc(Command(1, 1041, Bytes.parse("00 A4 04 00 06 F0 41 50 44 55 01 00")!!, 5000, Show("SELECT", true, From.SCRIPT, false, 12)))
        runCurrent()
        advanceTimeBy(3)
        runCurrent()
        assertEquals(12, feed.model.value.fault?.number)

        nfc.arrives(card)
        runCurrent()
        assertEquals(12, feed.model.value.fault?.number)
        advanceTimeBy(CardEngine.SETTLE_MS)
        runCurrent()
        assertNull(feed.model.value.fault)
        assertEquals("THE CARD LEFT", feed.model.value.exchanges.single().meaning)
    }

    /** Linked, the display shows the link's commands with ApduStudio's words, and the round trip. */
    @Test
    fun aLinkedFaceplateShowsTheCommandsAndTheRoundTrip() = runTest {
        nfc.arrives(FieldCard.typeA())
        store.keep(lab)
        val (feed, link) = feed()
        // The card settles, then the link begins: the screen's count begins there.
        advanceTimeBy(CardEngine.SETTLE_MS)
        runCurrent()
        val connection = transport.connects()
        link.link()
        runCurrent()
        connection.pc(PcHello(PcInfo(1, "1.5.0", "LAB-PC", 7816, listOf("192.168.1.30"))))
        runCurrent()
        connection.pc(Command(1, 1041, Bytes.parse("FF CA 00 00 00")!!, 5000, Show("GET DATA: the card’s UID", true, From.AGENT, false, 12)))
        runCurrent()
        advanceTimeBy(7)
        connection.pc(Meaning(1, "Success"))
        runCurrent()
        val model = feed.model.value
        assertEquals(LinkState.Linked("LAB-PC", "WI-FI", 7, sinceMs = CardEngine.SETTLE_MS), model.link)
        val shown = model.exchanges.single()
        assertEquals(12, shown.number)
        assertEquals("GET DATA: THE CARD’S UID", shown.name)
        assertEquals("AGENT", shown.origin)
        assertEquals("08 A1 23 45", Hex.format(shown.response))
        assertEquals(0x9000, shown.sw)
        assertEquals("SUCCESS", shown.meaning)
        assertFalse(shown.error)

        // A new link starts with nothing shown.
        link.stop()
        runCurrent()
        assertTrue(feed.model.value.exchanges.isEmpty())
    }

    private companion object {
        const val WALL = 1_797_000_000_000L
        const val CODE = "APDUSTUDIO-PAIR:1:7816:3C7A19E2058B41D60F9327AE5C18F46B:" +
            "90D4B36DAAF379104E31811387A31D458992A63772E962F9509580E7635018CC:192.168.1.20+10.0.0.5"
    }
}
