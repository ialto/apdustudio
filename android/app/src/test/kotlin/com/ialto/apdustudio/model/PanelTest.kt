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
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.NfcPower
import com.ialto.apdustudio.nfc.ReaderStatus
import com.ialto.apdustudio.nfc.Served
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Each state of the faceplate, in words and figures, before it is drawn. */
class PanelTest {
    private fun plate(scene: Scene, view: View? = null, at: Long = Demo.stillAt(scene)) =
        Panel.describe(Demo.model(scene, at), view, at)

    private fun Faceplate.lamp(label: String) = lamps.single { it.label == label }

    private fun Faceplate.exchange() = (content as Content.ExchangeView).panel

    /** A row's value with its spaces that don't break, between grouped bytes, as plain spaces. */
    private fun spaced(value: String) = value.replace('\u00A0', ' ')

    @Test
    fun liveShowsTheLastCommandItsBytesAndWhoSentIt() {
        val p = plate(Scene.LIVE)
        assertEquals("LINKED · DESKTOP-1 · WI-FI", p.status)
        assertEquals("RTT 9 MS", p.statusRight)
        val x = p.exchange()
        assertEquals("VERIFY", x.name)
        assertEquals(Badge("VERIFIES A PIN", BadgeStyle.FILLED), x.badge)
        assertEquals("AGENT · APPROVED IN THE WINDOW", x.origin)
        assertEquals("00 20 00 01 04 31 32 33 34", x.command)
        assertEquals("90 00", x.sw)
        assertEquals(Readout("LAST COMMAND", "11.2", "MS", "Last command: 11.2 milliseconds"), x.readout)
        assertEquals(listOf("READ BINARY", "GET DATA", "SELECT"), x.previous.map { it.name })
        assertEquals("018", x.counter)
        assertEquals(MainKey("STOP", "CLOSES THE LINK AT ONCE", MainStyle.STOP, MainAction.STOP, "Stop: closes the link with DESKTOP-1 at once"), p.main)
        assertTrue(p.keepScreenOn)
    }

    @Test
    fun lampsSayTheirState() {
        val p = plate(Scene.LIVE)
        assertEquals(listOf("NFC", "LINK", "CARD", "TX", "RX", "FAULT"), p.lamps.map { it.label })
        assertTrue(p.lamp("NFC").on && p.lamp("LINK").on && p.lamp("CARD").on)
        assertEquals("LINK on, DESKTOP-1", p.lamp("LINK").description)
        assertFalse(p.lamp("FAULT").on)
    }

    @Test
    fun txAndRxLightATenthOfASecondAtLeast() {
        // The VERIFY was sent at 2,700 ms of its loop and took 11.2 ms.
        val sent = Demo.START_MS + 2_700
        assertTrue(plate(Scene.LIVE, at = sent + 50).lamp("TX").on)
        assertFalse(plate(Scene.LIVE, at = sent + 50).lamp("RX").on)
        assertTrue(plate(Scene.LIVE, at = sent + 150).lamp("RX").on)
        assertFalse(plate(Scene.LIVE, at = sent + 250).lamp("RX").on)
        assertEquals("the faceplate is drawn again when RX goes out", sent + 200, plate(Scene.LIVE, at = sent + 150).nextChangeMs)
    }

    @Test
    fun aCommandRunningShowsItsTime() {
        // The long READ BINARY of the loop: 431 ms from 5,600 ms; under half a second, it isn't held.
        val x = plate(Scene.LIVE, at = Demo.START_MS + 5_900).exchange()
        assertEquals("RUNNING", x.readout.label)
        assertEquals("300", x.readout.digits)
        assertEquals("…", x.answer)
        assertEquals("WAITING FOR THE CARD", x.meaning)
    }

    @Test
    fun aLongCommandIsHeld() {
        val p = plate(Scene.HOLD)
        val x = p.exchange()
        assertEquals("RUNNING · ALLOWED 3.00 S", x.readout.label)
        assertEquals("1.42", x.readout.digits)
        assertEquals("S", x.readout.unit)
        assertEquals(Badge("HOLD STILL", BadgeStyle.FILLED), x.badge)
        assertEquals("16\u00A0384 BYTES ASKED · SCRIPT", x.origin)
        assertEquals(1.42f / 3f, x.deadlineBar!!, 0.001f)
        assertTrue(p.lamp("TX").on)
        assertEquals("the running command is in the trace", 1, p.trace.count { it.ageMs == 1_420L })
    }

    /** §9.3: a time out the phone shortened after a failed command says so. */
    @Test
    fun aShortenedTimeOutSaysSo() {
        val at = Demo.stillAt(Scene.LOST)
        val model = Demo.model(Scene.LOST, at)
        val f = model.fault!!
        val p = Panel.describe(model.copy(fault = Fault(f.number, f.name, f.command, 1_568, 1_570, f.atMs, shortened = true)), null, at)
        val x = p.exchange()
        assertEquals("NO ANSWER IN TIME", x.name)
        assertEquals("IT HAD 1.57 S, SHORTENED AFTER A FAILED COMMAND", x.origin)
        // Shortened, the next command has its whole time again: nothing to set in ApduStudio.
        assertEquals("LOOKING FOR IT AGAIN; APDUSTUDIO KNOWS IT LEFT", x.meaning)
    }

    /** A time out isn't a loss: the card may lie still; it needed more time, which ApduStudio's Phones dialog sets. */
    @Test
    fun aTimeOutSaysTheTimeTheCardHadAndWhereToGiveItMore() {
        val p = plate(Scene.LOST)
        val x = p.exchange()
        assertEquals("NO ANSWER IN TIME", x.name)
        assertEquals(Badge("FAULT", BadgeStyle.FAULT), x.badge)
        assertEquals(Readout("NO ANSWER", "----", "", "No answer"), x.readout)
        assertEquals("IT HAD 0.30 S", x.origin)
        // A run's --timeout gives less when shorter, and the phone can't tell which applied.
        assertEquals("MORE TIME? APDUSTUDIO › PHONES › TIME A CARD HAS FOR EACH COMMAND, OR THE RUN’S --TIMEOUT", x.meaning)
        assertTrue(p.lamp("FAULT").on)
        assertFalse(p.lamp("CARD").on)
        // Not a placement problem: no advice on laying the card.
        assertEquals(Bay(BayLook.SEARCHING, "LOOKING FOR THE CARD", "LOST 3 TIMES IN THE LAST MINUTE", ""), p.bay)
        // A card lost otherwise still gets it.
        val at = Demo.stillAt(Scene.LOST)
        val left = Demo.model(Scene.LOST, at).let { it.copy(fault = it.fault!!.let { f -> Fault(f.number, f.name, f.command, null, f.afterMs, f.atMs) }) }
        assertEquals("KEEP IT FLAT UNDER THE PHONE", Panel.describe(left, null, at).bay.line2)
    }

    /** The card left during a command: that, and that ApduStudio knows. */
    @Test
    fun aCardThatLeftDuringACommandIsLost() {
        val at = Demo.stillAt(Scene.LOST)
        val model = Demo.model(Scene.LOST, at)
        val f = model.fault!!
        val x = Panel.describe(model.copy(fault = Fault(f.number, f.name, f.command, null, 2_104, f.atMs)), null, at).exchange()
        assertEquals("CARD LOST", x.name)
        assertEquals("THE PHONE LOST THE CARD 2.10 S INTO THE COMMAND", x.origin)
        // A fault has no sender: where the display names the line, it says what happened.
        assertEquals("WHAT HAPPENED", x.originKey)
        // Listed by name, it is a fault; its command has its own line, and its readout, only dashes, none.
        assertEquals("FAULT", x.nameKey)
        assertEquals(f.name, x.commandName)
        assertFalse(x.readoutListed)
        val live = Panel.describe(Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE)), null, Demo.stillAt(Scene.LIVE)).exchange()
        assertEquals("FROM", live.originKey)
        assertEquals("COMMAND", live.nameKey)
        assertNull(live.commandName)
        assertTrue(live.readoutListed)
        assertEquals("LOOKING FOR IT AGAIN; APDUSTUDIO KNOWS IT LEFT", x.meaning)
    }

    /** The card gone, the last exchange stays, dimmed under a label that says it is from before. */
    @Test
    fun theLastExchangeIsMarkedAsBeforeOnceTheCardLeft() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        for (gone in listOf(CardState.Looking(at - 2_000), CardState.Unreachable, CardState.None)) {
            val x = Panel.describe(live.copy(reader = live.reader.copy(card = gone)), null, at).exchange()
            assertEquals("$gone", "BEFORE THE CARD LEFT", x.readout.label)
            assertEquals("Last command, before the card left: 11.2 milliseconds", x.readout.description)
            assertTrue("$gone", x.stale)
        }
        val x = Panel.describe(live, null, at).exchange()
        assertEquals("LAST COMMAND", x.readout.label)
        assertFalse(x.stale)
    }

    /** A card found again is a new activation: the command sent to the one before stays marked until one reaches it. */
    @Test
    fun theLastExchangeStaysBeforeUntilACommandReachesTheCardFoundAgain() {
        val at = Demo.stillAt(Scene.LIVE)
        val live = Demo.model(Scene.LIVE, at)
        val last = live.exchanges.last().let {
            Exchange(it.number, it.name, it.reads, it.does, it.origin, it.command, it.response, it.sw, it.meaning, it.error, it.nanos, it.sentAtMs, it.key, card = 4)
        }
        val inPlace = live.reader.card as CardState.InPlace
        fun with(number: Long?) = Panel.describe(
            live.copy(exchanges = live.exchanges.dropLast(1) + last, reader = live.reader.copy(card = inPlace.copy(number = number))), null, at,
        ).exchange()
        assertEquals("BEFORE THE CARD LEFT", with(5).readout.label)
        assertTrue(with(5).stale)
        assertEquals("LAST COMMAND", with(4).readout.label)
        assertFalse(with(4).stale)
        // An activation the phone doesn't know: nothing to compare.
        assertFalse(with(null).stale)
    }

    /** A storage card is a card in place, served as any (§8.5): the CARD lamp on, the display ready for its commands. */
    @Test
    fun aStorageCardIsACardInPlace() {
        val storage = plate(Scene.NFC_V, View.LIVE)
        assertTrue(storage.lamp("CARD").on)
        assertEquals("CARD on, a card in place", storage.lamp("CARD").description)
        assertTrue(storage.content is Content.ExchangeView)
        // Unfit: one name on the display and in the bay; that no PC is told of it, said once, by the foot.
        val unfitPlate = plate(Scene.UNFIT, View.LIVE)
        val unfit = unfitPlate.content as Content.Message
        assertEquals("CARD NOT PASSED ON", unfit.title)
        assertEquals("CARD NOT PASSED ON", unfitPlate.bay.title)
        assertEquals("This card said something the link can’t carry: its application data has 2 bytes, not 4. Try another card.", unfit.text)
        assertEquals("APDUSTUDIO SEES NO CARD", unfit.foot)
    }

    @Test
    fun placingTheCardDrawsTheMarkOverTheAntenna() {
        val p = plate(Scene.PLACE)
        val m = p.content as Content.Message
        assertEquals("PLACE THE CARD", m.title)
        assertEquals(Antenna.Declared(36, 51, 72, 157), m.target)
        // The card's state is the bay's: the chart's caption says only how to read it.
        assertEquals("LOG SCALE", p.traceRight)
        assertEquals("NO CARD YET", p.bay.title)
    }

    /** Seen on a Pixel 6: a card away from the antenna, and no PC yet. How to lay it shows, linked or not. */
    @Test
    fun withNoPcTheMarkShowsUntilACardIsFound() {
        val first = plate(Scene.FIRST)
        assertEquals("NO PC LINKED", first.status)
        assertTrue(first.nothingSent)
        val m = first.content as Content.Message
        assertEquals("PLACE THE CARD", m.title)
        assertEquals(Antenna.Declared(36, 51, 72, 157), m.target)
        assertTrue(m.text, m.text.contains("The CARD lamp lights when the phone finds it."))
        val model = Demo.model(Scene.FIRST, 0)
        fun with(card: CardState) = Panel.describe(model.copy(reader = model.reader.copy(card = card)), null, 0)
        assertEquals("PLACE THE CARD", (with(CardState.Looking(0)).content as Content.Message).title)
        assertEquals("PLACE THE CARD", (with(CardState.Unreachable).content as Content.Message).title)
        // A card in place, ISO-DEP or storage: the CARD view.
        assertTrue(with(CardState.InPlace(Demo.card, 0)).content is Content.Rows)
        assertTrue(with(CardState.InPlace(Demo.storage(Demo.memory), 0)).content is Content.Rows)
        // Pairing keeps its view, and what the phone told shows first.
        assertEquals("PCS THIS PHONE PAIRED WITH", (plate(Scene.PCS).content as Content.Rows).title)
        assertEquals("NO LOCAL NETWORK ACCESS", (plate(Scene.NO_NETWORK).content as Content.Message).title)
    }

    @Test
    fun withoutAnAntennaTheMessageSaysHowToFindIt() {
        val model = Demo.model(Scene.PLACE, 0).let { it.copy(phone = it.phone.copy(antenna = Antenna.NotGiven)) }
        val m = Panel.describe(model, null, 0).content as Content.Message
        assertNull(m.target)
        // The lamp lights whatever the phone does; it doesn't vibrate lying still, or with Vibration off.
        assertTrue(m.text.contains("Move the card slowly over the back of the phone until the CARD lamp lights."))
    }

    /** A storage card is shown as served: its technology and identifiers, what the phone reaches of its memory, its ATR. */
    @Test
    fun aStorageCardShowsItsTechnologyIdentifiersAndMemory() {
        val p = plate(Scene.NFC_V)
        assertEquals(
            Bay(BayLook.IN_PLACE, "CARD IN PLACE", "NFC-V · STORAGE · A1 23 45 67 89 AB 41 F0", "ATR 3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63"),
            p.bay,
        )
        val rows = plate(Scene.NFC_V, View.CARD).content as Content.Rows
        assertEquals(
            listOf(
                "TECHNOLOGY" to "NFC-V · STORAGE CARD", "UID" to "A1 23 45 67 89 AB 41 F0", "DSFID" to "00", "RESPONSE FLAGS" to "00",
                "MEMORY" to "BLOCKS, AS THE CARD SETS THEM", "LONGEST FRAME" to "253 BYTES",
            ),
            rows.rows.take(6).map { it.key to spaced(it.value) },
        )
        assertEquals(listOf("ATR", "IN PLACE FOR", "LOST"), rows.rows.drop(6).map { it.key })
        // A card served by NfcA, NfcB or NfcF: frames only, said so.
        val nfcA = CardFacts(Tech.A, Hex.parse("08 B2 34 56"), atqa = Hex.parse("04 00"), sak = Hex.parse("00"), served = Served.NFC_A)
        val model = Demo.model(Scene.NFC_V, Demo.stillAt(Scene.NFC_V))
        val described = Panel.describe(model.copy(reader = model.reader.copy(card = CardState.InPlace(Demo.storage(nfcA), 0))), View.CARD, 0)
        assertEquals("FRAMES ONLY, NO MEMORY COMMANDS", spaced((described.content as Content.Rows).rows.single { it.key == "MEMORY" }.value))
    }

    /** The classes Android offers for the card's memory, said to be Android's, on this phone (§6.1). */
    @Test
    fun aMemoryCardShowsTheClassAndroidOffersForIt() {
        val rows = plate(Scene.MEMORY, View.CARD).content as Content.Rows
        assertEquals(
            listOf("TECHNOLOGY", "UID", "ATQA", "SAK", "ANDROID OFFERS", "MEMORY", "LONGEST FRAME", "ATR", "IN PLACE FOR", "LOST"),
            rows.rows.map { it.key },
        )
        assertEquals("NFC-A · STORAGE CARD", spaced(rows.rows.first().value))
        assertEquals("MIFARE ULTRALIGHT", spaced(rows.rows.single { it.key == "ANDROID OFFERS" }.value))
        assertEquals("PAGES OF 4 BYTES", spaced(rows.rows.single { it.key == "MEMORY" }.value))
        assertEquals(
            "This card takes no APDUs of its own: scripts reach its memory with PC/SC’s class FF commands, " +
                "which this app carries out as a contactless PC/SC reader does. Its ATR is built so too. " +
                "Android on this phone offers MIFARE Ultralight for this card; another phone may not, whatever the card.",
            rows.note,
        )
        // A card for which Android offers none has no such row, nor words.
        val nfcV = plate(Scene.NFC_V, View.CARD).content as Content.Rows
        assertTrue(nfcV.rows.none { it.key == "ANDROID OFFERS" })
        assertFalse(nfcV.note!!.contains("Android"))
    }

    @Test
    fun aCardInPlaceShowsTheClassesAndroidOffersInTheirOrder() {
        val model = Demo.model(Scene.PROBE, Demo.stillAt(Scene.PROBE))
        val facts = Demo.card.facts
        val both = CardFacts(
            facts.tech, facts.uid, facts.atqa, facts.sak, historical = facts.historical,
            storage = setOf(StorageClass.MIFARE_ULTRALIGHT, StorageClass.MIFARE_CLASSIC),
        )
        val card = CardState.InPlace(CardInfo(both, Demo.card.atr, Demo.card.limits), 0)
        val p = Panel.describe(model.copy(reader = model.reader.copy(card = card)), View.CARD, Demo.stillAt(Scene.PROBE))
        val rows = p.content as Content.Rows
        // Each class's words held together on a line.
        assertEquals("MIFARE\u00A0CLASSIC · MIFARE\u00A0ULTRALIGHT", rows.rows.single { it.key == "ANDROID OFFERS" }.value)
        assertEquals(
            "Android on this phone offers MIFARE Classic and MIFARE Ultralight for this card; another phone may not, whatever the card.",
            rows.note,
        )
    }

    /** A card whose answer doesn't fit a `card` message is shown, with why, and no PC is told (§6.1). */
    @Test
    fun aCardThatDoesntFitTheLinkIsShownAndWhy() {
        assertEquals(Bay(BayLook.EMPTY, "CARD NOT PASSED ON", "NFC-B · 1A 2B 3C 4D", "THE LINK CAN’T CARRY ITS DATA"), plate(Scene.UNFIT).bay)
        val rows = plate(Scene.UNFIT, View.CARD).content as Content.Rows
        assertEquals("NOT PASSED ON", rows.rows.first().value)
        assertEquals("A1 23", spaced(rows.rows.single { it.key == "APPLICATION DATA" }.value))
        assertEquals(
            "This card said something the link can’t carry: its application data has 2 bytes, not 4. This phone tells no PC of it.",
            rows.note,
        )
    }

    @Test
    fun withNoPcTheCardIsShownAndNothingIsSent() {
        val p = plate(Scene.PROBE)
        assertEquals("NO PC LINKED", p.status)
        assertTrue(p.nothingSent)
        assertTrue(p.trace.isEmpty())
        val rows = p.content as Content.Rows
        assertEquals("THE CARD", rows.title)
        assertEquals(
            listOf("TECHNOLOGY", "UID", "ATQA", "SAK", "ATR", "HISTORICAL", "IN PLACE FOR", "LOST"),
            rows.rows.map { it.key },
        )
        assertEquals("04 00", spaced(rows.rows[2].value))
        assertEquals("3B 84 80 01 41 50 44 55 05", spaced(rows.rows[4].value))
        // The text the bytes read, on a line of its own.
        assertEquals("41 50 44 55\n\"APDU\"", spaced(rows.rows[5].value))
        assertEquals("02:14", rows.rows[6].value)
        // That nothing is sent is the chart's to say.
        assertNull(rows.note)
        assertEquals(MainAction.LINK, p.main.action)
        assertEquals("TO DESKTOP-1, LAST LINKED", p.main.sub)
        assertFalse(p.keepScreenOn)
        assertEquals(View.CARD, p.keys.single { it.selected }.view)
    }

    @Test
    fun theLiveKeyWithNoPcSaysSo() {
        val m = plate(Scene.PROBE, View.LIVE).content as Content.Message
        // The title says what the status line doesn't.
        assertEquals("READY FOR A PC", m.title)
    }

    @Test
    fun withoutALinkPcsTakesLogsPlace() {
        assertEquals(listOf("LIVE", "CARD", "PHONE", "PCS"), plate(Scene.PROBE).keys.map { it.view.key })
        assertEquals(listOf("LIVE", "CARD", "PHONE", "LOG"), plate(Scene.LIVE).keys.map { it.view.key })
    }

    @Test
    fun pairingListsThePcsToForgetAndScans() {
        val p = plate(Scene.PCS)
        // LIVE leaves pairing; PCS stays where it is without a link, lit.
        assertEquals(listOf("LIVE", "CARD", "HELP", "PCS"), p.keys.map { it.view.key })
        assertEquals(listOf(false, false, false, true), p.keys.map { it.selected })
        assertEquals("NO PC LINKED", p.status)
        val rows = p.content as Content.Rows
        assertEquals("PCS THIS PHONE PAIRED WITH", rows.title)
        assertNull(rows.fingerprint)
        assertEquals(
            listOf(
                // As ApduStudio's window says, last linked or not linked yet.
                KeyValue("DESKTOP-1", "LAST LINKED TODAY", forget = "DESKTOP-1", detail = "FINGERPRINT 5E1F 0A2B 3C4D 6E7F"),
                KeyValue("LAB-PC", "LAST LINKED 3\u00A0DAYS\u00A0AGO", forget = "LAB-PC", detail = "FINGERPRINT C0DE 1234 F00D 5678"),
                KeyValue("BENCH-PC", "NOT LINKED YET", forget = "BENCH-PC", detail = "FINGERPRINT B0A7 4E21 99C3 07D5"),
            ),
            rows.rows,
        )
        assertTrue(rows.note!!.startsWith(Panel.PAIR_ONLY))
        assertTrue(rows.note.endsWith("Touch a PC to forget it."))
        assertEquals(MainStyle.SCAN, p.main.style)
        assertEquals(MainAction.SCAN, p.main.action)
    }

    @Test
    fun aScannedCodeShowsTheValueToCompareUnderItsOwnLabel() {
        val p = plate(Scene.PAIR)
        val rows = p.content as Content.Rows
        assertEquals("COMPARE WITH APDUSTUDIO’S WINDOW", rows.title)
        assertEquals(listOf("4F2A 9C1D", "77E0 B315"), rows.fingerprint)
        assertEquals(listOf(KeyValue("NOW", "WAITING FOR THE PC’S ANSWER")), rows.rows)
        assertEquals(
            Panel.PAIR_ONLY + "\n\n" +
                // The name ApduStudio's window gives this phone.
                "ApduStudio’s window shows a value when this phone, “Pixel 6”, asks to pair. Choose “Pair” there only if it is this one, all four groups, and “No” otherwise.",
            rows.note,
        )
        // The window's Stop pairing, on a plain key: no link is live.
        assertEquals(MainKey("STOP", "PAIRING", MainStyle.PLAIN, MainAction.STOP, "Stop pairing"), p.main)
    }

    @Test
    fun theLocalNetworkIsAskedForWithItsReason() {
        val model = Demo.model(Scene.PAIR, Demo.stillAt(Scene.PAIR))
        val asking = model.copy(link = (model.link as LinkState.Pairing).copy(stage = PairStage.LOCAL_NETWORK))
        val rows = Panel.describe(asking, null, Demo.stillAt(Scene.PAIR)).content as Content.Rows
        assertEquals(listOf(KeyValue("NOW", "ASKING FOR THE LOCAL NETWORK")), rows.rows)
        assertEquals(
            Panel.PAIR_ONLY + "\n\nTo reach the PC whose code you scanned, ApduStudio for Android needs your local network. It connects to that PC only.",
            rows.note,
        )
    }

    @Test
    fun theLocalNetworkRefusedLeadsToTheAppsSettings() {
        val p = plate(Scene.NO_NETWORK)
        val m = p.content as Content.Message
        assertEquals("NO LOCAL NETWORK ACCESS", m.title)
        // Where to allow it, said once: by the foot, over the key.
        assertEquals("Without local network access, this phone can’t reach your PC.", m.text)
        assertEquals("ALLOW IT IN ANDROID’S SETTINGS: THE KEY BELOW OPENS THEM", m.foot)
        // Android's settings, named so, apart from the app's own behind the gear.
        assertEquals("ALLOW IT IN ANDROID’S SETTINGS: THE KEY BELOW OPENS THEM", m.foot)
        assertEquals(MainKey("ALLOW", "IN ANDROID’S SETTINGS", MainStyle.PLAIN, MainAction.APP_SETTINGS, "Allow it in Android’s settings"), p.main)
    }

    /** Two PCs of one name differ by their key, as ApduStudio's window shows keys. */
    @Test
    fun twoPcsOfOneNameShowTheirKeys() {
        val t = Demo.START_MS
        val link = LinkState.Pairing(listOf(PairedPc("DESKTOP-1", 0, "a", "1111 2222 3333 4444"), PairedPc("DESKTOP-1", 0, "b", "AAAA BBBB CCCC DDDD")))
        val rows = (Panel.describe(Demo.model(Scene.PCS, t).copy(link = link), null, t).content as Content.Rows).rows
        assertEquals(listOf("DESKTOP-1", "DESKTOP-1"), rows.map { it.key })
        // The PC's fingerprint, as phone-link.md and ApduStudio's window name it.
        assertEquals(listOf("FINGERPRINT 1111 2222 3333 4444", "FINGERPRINT AAAA BBBB CCCC DDDD"), rows.map { it.detail })
        assertEquals(listOf("a", "b"), rows.map { it.forget })
    }

    @Test
    fun forgettingAsksFirst() {
        val p = plate(Scene.FORGET)
        val m = p.content as Content.Message
        assertEquals("FORGET LAB-PC?", m.title)
        // The key holds on one line.
        assertTrue(m.text, m.text.startsWith("This phone forgets LAB-PC (fingerprint C0DE\u00A01234\u00A0F00D\u00A05678), "))
        assertEquals(MainAction.FORGET, p.main.action)
        assertEquals(MainStyle.STOP, p.main.style)
        assertEquals("TO KEEP IT, GO BACK", m.foot)
    }

    @Test
    fun linkingCanBeStopped() {
        val p = plate(Scene.LINKING)
        assertEquals("LINKING · DESKTOP-1", p.status)
        assertEquals("CONNECTING", (p.content as Content.Message).title)
        // Nothing is live yet: a plain key, not the red STOP of a link.
        assertEquals(MainKey("STOP", "TRYING DESKTOP-1", MainStyle.PLAIN, MainAction.STOP, "Stop trying to link to DESKTOP-1"), p.main)
        // The LINK lamp amber while it tries.
        assertEquals(Lamp("LINK", true, LampColor.AMBER, "LINK trying, DESKTOP-1"), p.lamp("LINK"))
        assertTrue(p.nothingSent)
    }

    /** PCS while linking: the status line says the phone goes on linking, the note until when. */
    @Test
    fun pcsWhileLinkingSaysTheLinkingGoesOn() {
        val pcs = Demo.model(Scene.PCS, later)
        val list = pcs.copy(link = (pcs.link as LinkState.Pairing).copy(linking = "DESKTOP-1"))
        val p = Panel.describe(list, null, later)
        assertEquals("LINKING · DESKTOP-1", p.status)
        // The LINK lamp says the same.
        assertEquals(Lamp("LINK", true, LampColor.AMBER, "LINK trying, DESKTOP-1"), p.lamp("LINK"))
        assertEquals(Lamp("LINK", false, LampColor.GREEN, "LINK off, no PC"), Panel.describe(pcs, null, later).lamp("LINK"))
        val note = (p.content as Content.Rows).note!!
        assertTrue(note, note.startsWith("This phone goes on linking to DESKTOP-1 while this list shows. Scanning a code stops that."))
        assertEquals(MainAction.SCAN, p.main.action)
        // The list alone is no pairing; a scanned code starts one.
        assertEquals("NO PC LINKED", Panel.describe(pcs, null, later).status)
        assertEquals("PAIRING A PC", plate(Scene.PAIR).status)
    }

    /** Linking again after a cause, the title says it, the status line what the phone does. */
    @Test
    fun linkingAgainSaysWhy() {
        fun linking(told: Told) =
            Panel.describe(Demo.model(Scene.LINKING, later).copy(link = LinkFeed.linking("DESKTOP-1", told)), null, later)
        val closed = linking(Told.closedBy("DESKTOP-1"))
        assertEquals("LINKING · DESKTOP-1", closed.status)
        val m = closed.content as Content.Message
        // Still trying, said first; what ended the link, the first sentence; where the PC listens, the foot.
        assertEquals(Content.Message("TRYING AGAIN", Told.closedBy("DESKTOP-1").text, "ON THE PC: PHONES › LISTEN FOR THE PAIRED PHONES"), m)
        val unreached = Told.unreachable("DESKTOP-1")
        assertEquals(Content.Message("TRYING AGAIN", unreached.text, "ON THE PC: PHONES › LISTEN FOR THE PAIRED PHONES"), linking(unreached).content)
        // Listening on the PC brings back only a PC not reached or closed; Android's cut, or another end, says no more than that it tries.
        for (told in listOf(Told.away("DESKTOP-1"), Told.ended("DESKTOP-1"), Told.protocol("DESKTOP-1"))) {
            assertEquals(Content.Message("TRYING AGAIN", told.text, ""), linking(told).content)
        }
        // A command that may or may not have reached the card keeps its title; that the phone tries again, the foot.
        assertEquals(
            Content.Message("LINK ENDED DURING A COMMAND", Told.UNANSWERED.text, "THIS PHONE IS TRYING AGAIN"),
            linking(Told.UNANSWERED).content,
        )
        // Its text doesn't say its title again.
        assertEquals("Whether the card received the last command isn’t known.", Told.UNANSWERED.text)
        assertEquals(MainAction.STOP, closed.main.action)
        assertEquals(MainStyle.PLAIN, closed.main.style)
    }

    @Test
    fun whatTheLinkToldShowsFirstWithoutALink() {
        val model = Demo.model(Scene.PROBE, Demo.stillAt(Scene.PROBE)).copy(notice = Notice("THE PC FORGOT THIS PHONE", "DESKTOP-1 forgot this phone: pair again to use it."))
        assertEquals(View.LIVE, Panel.defaultView(model))
        val m = Panel.describe(model, null, Demo.stillAt(Scene.PROBE)).content as Content.Message
        assertEquals("THE PC FORGOT THIS PHONE", m.title)
        assertTrue(m.alarm)
    }

    @Test
    fun theHelpSaysWhatAPairedPcCanDoAndOffersNoTypedCode() {
        val help = plate(Scene.PAIR, View.HELP).content as Content.Rows
        assertEquals("4 SAME VALUE? CHOOSE PAIR ON THE PC", help.rows.last().let { "${it.key} ${it.value}" })
        val note = help.note!!
        assertTrue(note, note.contains("Pair only with a PC you control. While linked, it can send any command to the card you lay on this phone."))
        assertFalse(note.contains("type", ignoreCase = true))
    }

    @Test
    fun thePhoneViewSaysWhatAndroidDoesntGive() {
        val rows = plate(Scene.LIVE, View.PHONE).content as Content.Rows
        val values = rows.rows.associate { it.key to it.value }
        assertEquals("PIXEL 6 · ANDROID 17", values["PHONE"])
        assertEquals("ST (READ FROM THE PHONE’S FILES)", values["NFC STACK"])
        assertEquals("NOT GIVEN BY ANDROID", values["NFC FIRMWARE"])
        assertEquals("65\u00A0279 BYTES", values["LONGEST COMMAND"])
        // Android's default, not the time a command has: ApduStudio gives each its own.
        assertEquals("618 MS", values["ANDROID’S DEFAULT TIME"])
        assertTrue(rows.note!!, rows.note.startsWith("Each command has the time ApduStudio gives it (“Time a card has for each command”, in its Phones dialog), not Android’s default."))
        // No version that will date.
        assertTrue(rows.note, rows.note.contains("on recent Android versions ends the link"))
        assertEquals(Antenna.Declared(36, 51, 72, 157), rows.antenna)
    }

    /** WI-FI LOW LATENCY says what the app asked and what Android answered, never more. */
    @Test
    fun thePhoneViewSaysWhatWasAskedOfWifi() {
        fun said(model: ReaderModel) = (Panel.describe(model, View.PHONE, 0).content as Content.Rows).rows.single { it.key == "WI-FI LOW LATENCY" }.value
        val linked = Demo.model(Scene.LIVE, Demo.stillAt(Scene.LIVE))
        assertEquals("ASKED OF ANDROID", said(linked))
        assertEquals("REFUSED BY ANDROID", said(linked.copy(lowLatency = LowLatency.REFUSED)))
        assertEquals("NOT GIVEN BY ANDROID", said(linked.copy(lowLatency = LowLatency.NOT_GIVEN)))
        assertEquals("OFF", said(ReaderModel(ReaderStatus(), Demo.phone)))
        val note = (Panel.describe(linked, View.PHONE, 0).content as Content.Rows).note!!
        assertTrue(note.contains("asks Android for Wi-Fi’s low latency"))
    }

    @Test
    fun withoutACardThePhonesLimitsWait() {
        val model = ReaderModel(ReaderStatus(), Demo.phone)
        val values = (Panel.describe(model, View.PHONE, 0).content as Content.Rows).rows.associate { it.key to it.value }
        assertEquals("SHOWN WITH A CARD", values["LONGEST COMMAND"])
    }

    @Test
    fun theLogIsNewestFirstAndMarksWhatDoesntOnlyRead() {
        val log = plate(Scene.LIVE, View.LOG).content as Content.Log
        assertEquals("VERIFY *", log.rows[0].name)
        // All the link keeps, not the last 8.
        assertEquals(18, log.rows.size)
        assertEquals("18 EXCHANGES, NEWEST FIRST", log.title)
        assertEquals((18 downTo 1).toList(), log.rows.map { it.number })
        assertTrue(log.rows.any { it.error && it.sw == "6A 83" })
        assertEquals("Exchange 18, VERIFY, not a reading command, status 90 00, 11.2 milliseconds", log.rows[0].spoken)
    }

    private val heldAt = Demo.stillAt(Scene.LIVE)

    /** Two more exchanges answered after [heldAt]: GET DATA, then READ RECORD. */
    private val later = Demo.START_MS + 4_700

    private fun held() = Review(Demo.model(Scene.LIVE, heldAt).exchanges)

    @Test
    fun theLogHoldsStillWhileNewExchangesCome() {
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, held())
        val log = p.content as Content.Log
        assertEquals(18, log.rows.size)
        assertEquals(18, log.rows[0].number)
        // A badge that can't be taken for the live state, and what came since.
        assertEquals(Badge("PAST · #1–#18", BadgeStyle.FILLED), p.statusBadge)
        assertEquals("", p.status)
        assertEquals("+2 NEW", p.statusRight)
        assertEquals(
            "Past exchanges 1 to 18, held while you read: not live. 2 new exchanges since. LOG again brings them in.",
            p.statusSpoken,
        )
        assertFalse(p.traceDimmed)
    }

    @Test
    fun liveIsUnchangedByAReviewItDoesntShow() {
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LIVE, later, held())
        assertNull(p.statusBadge)
        assertNull(p.statusSpoken)
        assertEquals("LINKED · DESKTOP-1 · WI-FI", p.status)
        assertEquals("RTT 9 MS", p.statusRight)
    }

    @Test
    fun aPastExchangeOpensInFullWithWhereItStands() {
        val review = held().opening(held().held.first { it.number == 14 }.key)
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, review)
        val x = (p.content as Content.Past).panel
        assertEquals("READ BINARY", x.name)
        assertEquals("014", x.counter)
        assertEquals(Readout("THE CARD TOOK", "431", "MS", "The card took 431 milliseconds"), x.readout)
        assertEquals("00 B0 00 00 00 10 00", x.command)
        // All 4 096 bytes, none cut.
        assertEquals(4_096, x.answer.split(' ').size)
        assertEquals("COMMAND 7 · ANSWER 4\u00A0096 + SW", x.sizes)
        assertEquals("5 OF 18", x.position)
        assertEquals("Exchange 5 of 18, newest first", x.positionSpoken)
        assertTrue(x.older)
        assertTrue(x.newer)
        assertEquals(Badge("PAST #14", BadgeStyle.FILLED), p.statusBadge)
        val age = later - review.opened()!!.sentAtMs
        assertEquals("SENT ${age / 1000} S AGO", p.status)
        assertEquals("Past exchange 14, sent ${age / 1000} seconds ago: not live. 2 new exchanges since.", p.statusSpoken)
        assertTrue(p.keys.single { it.view == View.LOG }.selected)
    }

    @Test
    fun theKeysStopAtTheHeldListsEnds() {
        val newest = held().opening(held().held.last().key)
        assertFalse(describePast(newest).newer)
        assertTrue(describePast(newest).older)
        assertEquals("1 OF 18", describePast(newest).position)
        assertEquals(newest.open, newest.step(1).open)
        val oldest = held().opening(held().held.first().key)
        assertFalse(describePast(oldest).older)
        assertEquals(oldest.open, oldest.step(-1).open)
        assertEquals(1, oldest.step(1).open)
        assertNull(held().step(1).open)
    }

    private fun describePast(r: Review) = (Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, r).content as Content.Past).panel

    @Test
    fun backToTheListShowsTheOneReadLast() {
        val read = held().opening(held().held.first { it.number == 14 }.key).step(-1)
        val log = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, read.close()).content as Content.Log
        assertEquals(13, log.rows[log.focus!!].number)
    }

    @Test
    fun aKeyTheHeldListDoesntHaveOpensNothing() {
        assertNull(held().opening(ExchangeKey(1, 999)).open)
        // The same request id on another link is another exchange.
        assertNull(held().opening(ExchangeKey(2, held().held.last().key.id)).open)
    }

    @Test
    fun theRowsUnderLiveOpenTheirExchange() {
        val rows = plate(Scene.LIVE).exchange().previous
        assertEquals(listOf(17, 16, 15), rows.map { it.number })
        val ids = Demo.model(Scene.LIVE, heldAt).exchanges.associate { it.number to it.key }
        assertEquals(listOf(17, 16, 15).map { ids[it] }, rows.map { it.key })
    }

    @Test
    fun anExchangeReadWithinTheTraceIsMarkedOnIt() {
        val recent = held().opening(held().held.last().key)
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, recent)
        assertEquals(1, p.trace.count { it.marked })
        assertFalse(p.traceDimmed)
        assertEquals("The exchange you are reading is marked.", p.traceNote)
    }

    @Test
    fun anExchangeReadOlderThanTheTraceDimsIt() {
        val old = held().opening(held().held.first().key)
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, old)
        assertTrue(p.trace.none { it.marked })
        assertTrue(p.traceDimmed)
        assertEquals("The exchange you are reading is older than these 10 seconds: the trace is dimmed.", p.traceNote)
    }

    @Test
    fun theAgeOfAPastExchangeCountsSecondsThenMinutes() {
        assertEquals("0 S AGO", Panel.ago(400))
        assertEquals("59 S AGO", Panel.ago(59_999))
        assertEquals("2 MIN AGO", Panel.ago(134_000))
        assertEquals("1 H 02 MIN AGO", Panel.ago(3_720_000))
    }

    /**
     * Linked, the screen stays on while a command runs. With a card in place, which the PC may
     * hold, it stays on an hour after the last command, card change or link; with no card, 10
     * minutes after the last command, loss or link: then the phone locks as Android sets it. The
     * PHONE view says which.
     */
    @Test
    fun theScreenStaysOnAnHourWithACardAndTenMinutesWithout() {
        val withCard = Demo.model(Scene.LIVE, later).copy(running = null, fault = null)
        val inPlace = withCard.reader.card as CardState.InPlace
        val changed = maxOf(withCard.exchanges.last().answeredAtMs, inPlace.sinceMs)
        val hour = changed + Panel.SCREEN_WITH_CARD_MS
        assertEquals(hour, Panel.screenOnUntil(withCard))
        assertTrue(Panel.describe(withCard, null, hour - 1).keepScreenOn)
        assertFalse(Panel.describe(withCard, null, hour).keepScreenOn)
        // A card laid again restarts the hour.
        val laidAgain = withCard.copy(reader = withCard.reader.copy(card = inPlace.copy(sinceMs = hour)))
        assertTrue(Panel.describe(laidAgain, null, hour + 1).keepScreenOn)
        val note = (Panel.describe(withCard, View.PHONE, later).content as Content.Rows).note!!
        assertTrue(note, note.contains("\n\nLinked, with a card on it, the phone doesn’t lock"))
        // The card lost: 10 minutes from its loss.
        val lostAt = withCard.exchanges.last().answeredAtMs + 60_000
        val looking = withCard.copy(reader = withCard.reader.copy(card = CardState.Looking(lostAt), losses = listOf(lostAt)))
        assertEquals(lostAt + Panel.SCREEN_ON_MS, Panel.screenOnUntil(looking))
        // No card: 10 minutes from the last command.
        val base = withCard.copy(reader = withCard.reader.copy(card = CardState.None, losses = emptyList()))
        val until = base.exchanges.last().answeredAtMs + Panel.SCREEN_ON_MS
        assertEquals(until, Panel.screenOnUntil(base))
        assertTrue(Panel.describe(base, null, until - 1).keepScreenOn)
        assertEquals(until, Panel.describe(base, View.PHONE, until - 1_000).nextChangeMs)
        assertFalse(Panel.describe(base, null, until).keepScreenOn)
        fun screen(at: Long) = (Panel.describe(base, View.PHONE, at).content as Content.Rows).rows.single { it.key == "SCREEN" }.value
        assertEquals("KEPT ON", screen(until - 1))
        assertEquals("AS ANDROID SETS IT", screen(until))
        // A new link restarts the count; a command running keeps the screen on; no PC, Android's own.
        val relinked = base.copy(link = (base.link as LinkState.Linked).copy(sinceMs = until))
        assertTrue(Panel.describe(relinked, null, until + 1).keepScreenOn)
        assertEquals(Long.MAX_VALUE, Panel.screenOnUntil(Demo.model(Scene.HOLD, later)))
        assertNull(Panel.screenOnUntil(Demo.model(Scene.PROBE, later)))
    }

    /** Linked again after Android cut the network: LIVE says so, as news, with the exchanges kept. */
    @Test
    fun linkedAgainAfterBeingAwayIsSaidCalmly() {
        val notice = LinkFeed.notice(Told.away("DESKTOP-1"))
        val model = Demo.model(Scene.LIVE, later).copy(notice = notice)
        val m = Panel.describe(model, null, later).content as Content.Message
        assertEquals("LINKED AGAIN", m.title)
        assertEquals(
            "The link to DESKTOP-1 ended while this app was off the screen (some Android versions cut an app’s network then). " +
                "This phone linked again, and LOG keeps the exchanges.",
            m.text,
        )
        // What brings LIVE back.
        assertEquals("THE NEXT COMMAND SHOWS HERE", m.foot)
        assertFalse(m.alarm)
        // LOG still holds them.
        val log = Panel.describe(model, View.LOG, later, Review(model.exchanges)).content as Content.Log
        assertEquals(model.exchanges.size, log.rows.size)
    }

    @Test
    fun aLogHeldEmptyCountsWhatCameSince() {
        val p = Panel.describe(Demo.model(Scene.LIVE, later), View.LOG, later, Review(emptyList()))
        val log = p.content as Content.Log
        assertEquals("NO EXCHANGE YET", log.title)
        assertNull(p.statusBadge)
        assertEquals("+20 NEW", p.statusRight)
    }

    @Test
    fun nfcOffSaysSoAndOpensItsSettings() {
        val p = plate(Scene.NFC_OFF, View.LIVE)
        val m = p.content as Content.Message
        assertEquals("NFC IS OFF", m.title)
        assertTrue(m.alarm)
        assertEquals(MainAction.NFC_SETTINGS, p.main.action)
        assertFalse(p.lamp("NFC").on)
        assertEquals("NFC OFF", p.statusRight)
    }

    @Test
    fun theTraceKeepsTenSecondsAndMarksCommandsThatDontOnlyRead() {
        val p = plate(Scene.LIVE)
        assertTrue(p.trace.all { it.ageMs in 0..10_000 })
        assertTrue(p.trace.any { it.outlined })
        assertTrue(p.trace.any { it.error })
        assertEquals("LOG SCALE", p.traceRight)
    }

    /** That nothing is sent is the chart's to say; the display's foot and the bay give the next step. */
    @Test
    fun theNextStepTakesThePlaceOfNothingIsSent() {
        val probe = plate(Scene.PROBE, View.LIVE)
        val m = probe.content as Content.Message
        assertFalse(m.text, m.text.contains("sent", ignoreCase = true))
        assertEquals("TO SEND THE CARD COMMANDS, LINK: THE KEY BELOW", m.foot)
        assertTrue(probe.nothingSent)
        val first = plate(Scene.FIRST)
        // The phone doesn't vibrate lying still, or with Vibration off; the lamp always lights.
        assertEquals(Bay(BayLook.EMPTY, "NO CARD", "LAY ONE UNDER THE PHONE", "CARD LAMP LIGHTS ON FINDING ONE"), first.bay)
        val off = plate(Scene.NFC_OFF)
        assertEquals(Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "WHILE NFC IS OFF", ""), off.bay)
        // A pairing notice ends with its own next step, in its text: no foot that says nothing.
        assertEquals("", (Panel.describe(Demo.model(Scene.PCS, 0).copy(notice = LinkFeed.notice(Told.NO_PAIRING)), null, 0).content as Content.Message).foot)
    }

    /** The main key names the PC it links to by its last link, or by its pairing if it never linked. */
    @Test
    fun theLinkKeySaysLastLinkedOrLastPaired() {
        val at = Demo.stillAt(Scene.PROBE)
        val model = Demo.model(Scene.PROBE, at)
        assertEquals("TO DESKTOP-1, LAST LINKED", Panel.describe(model, null, at).main.sub)
        val never = model.copy(link = LinkState.None("BENCH-PC", lastLinked = false))
        assertEquals("TO BENCH-PC, LAST PAIRED", Panel.describe(never, null, at).main.sub)
    }

    /** NFC that doesn't answer is said so by the lamp, the status line and the bay alike. */
    @Test
    fun nfcNotAnsweringIsSaidSoEverywhere() {
        val at = Demo.stillAt(Scene.PROBE)
        val model = Demo.model(Scene.PROBE, at).let { it.copy(reader = it.reader.copy(notAnswering = true, card = CardState.None)) }
        val p = Panel.describe(model, View.LIVE, at)
        assertEquals(Lamp("NFC", false, LampColor.GREEN, "NFC lamp off, NFC on but not answering"), p.lamp("NFC"))
        assertEquals("NFC NOT ANSWERING", p.statusRight)
        assertEquals("NFC NOT ANSWERING", (p.content as Content.Message).title)
        assertEquals(Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "WHILE NFC ISN’T ANSWERING", ""), p.bay)
        assertEquals(MainAction.NFC_SETTINGS, p.main.action)
    }

    /** A phone with no NFC offers no pairing, and doesn't promise limits it can't show. */
    @Test
    fun aPhoneWithNoNfcOffersNothingItCantDo() {
        val at = Demo.stillAt(Scene.NFC_OFF)
        val model = Demo.model(Scene.NFC_OFF, at).let { it.copy(reader = it.reader.copy(power = NfcPower.ABSENT)) }
        val p = Panel.describe(model, null, at)
        assertEquals(MainKey("NO NFC", "THIS PHONE CAN’T BE A READER", MainStyle.PLAIN, MainAction.NONE, "No NFC: this phone can’t be a reader"), p.main)
        assertEquals("", (p.content as Content.Message).foot)
        assertEquals(Bay(BayLook.EMPTY, "NO CARD CAN BE SEEN", "THIS PHONE HAS NO NFC", ""), p.bay)
        val values = (Panel.describe(model, View.PHONE, at).content as Content.Rows).rows.associate { it.key to it.value }
        assertEquals("NO NFC ON THIS PHONE", values["LONGEST COMMAND"])
    }

    /** Only an agent's commands wait for an approval; a typed one or a script's doesn't. */
    @Test
    fun theLogsNoteSaysWhoseCommandsWaitForAnApproval() {
        val log = plate(Scene.LIVE, View.LOG).content as Content.Log
        assertTrue(log.note, log.note.contains("* Doesn’t only read: an agent’s waits for your approval in ApduStudio’s window."))
        assertFalse(log.note, log.note.contains("approved in"))
    }

    /** HELP's steps are a numbered sequence, not key and value. */
    @Test
    fun helpIsANumberedSequence() {
        val help = plate(Scene.PAIR, View.HELP).content as Content.Rows
        assertTrue(help.numbered)
        assertEquals(listOf("1", "2", "3", "4"), help.rows.map { it.key })
        assertFalse((plate(Scene.LIVE, View.PHONE).content as Content.Rows).numbered)
    }

    /** Bytes in rows break between groups of four, and never leave one byte alone on a line. */
    @Test
    fun bytesInRowsAreGroupedByFour() {
        val nb = '\u00A0'
        assertEquals("08${nb}A1${nb}23${nb}45", Panel.grouped(Hex.parse("08 A1 23 45")))
        assertEquals("08${nb}A1${nb}B2${nb}C3 D4${nb}E5${nb}F6${nb}07 18${nb}29", Panel.grouped(Hex.parse("08 A1 B2 C3 D4 E5 F6 07 18 29")))
        // Nine bytes: the last joins the group before it.
        assertEquals("3B${nb}84${nb}80${nb}01 41${nb}50${nb}44${nb}55${nb}05", Panel.grouped(Hex.parse("3B 84 80 01 41 50 44 55 05")))
        assertEquals("00", Panel.grouped(Hex.parse("00")))
    }

    /** A line that ends in bytes is shortened to whole bytes, the first ones and the last two. */
    @Test
    fun aLineOfBytesIsShortenedToWholeBytes() {
        val line = "NFC-A · ISO-DEP · 08 A1 B2 C3 D4 E5 F6 07 18 29"
        assertEquals(line, Panel.fitBytes(line) { true })
        val fits = { text: String -> text.length <= 36 }
        assertEquals("NFC-A · ISO-DEP · 08 A1 B2 … 18 29", Panel.fitBytes(line, fits))
        assertEquals("ATR 3B … 55 05", Panel.fitBytes("ATR 3B 84 80 01 41 50 44 55 05") { it.length <= 14 })
        // Too narrow for even one first byte: the last two, after the ellipsis.
        assertEquals("ATR … 55 05", Panel.fitBytes("ATR 3B 84 80 01 41 50 44 55 05") { it.length <= 12 })
        // No bytes at its end: left for the line to cut.
        assertEquals("CARD IN PLACE", Panel.fitBytes("CARD IN PLACE") { false })
    }

    /** How often the card was lost, in one phrasing for CARD and the bay. */
    @Test
    fun lossesAreSaidOneWay() {
        val at = Demo.stillAt(Scene.PROBE)
        val model = Demo.model(Scene.PROBE, at)
        fun lost(losses: List<Long>, card: CardState) =
            model.copy(reader = model.reader.copy(card = card, losses = losses)).let { m ->
                val rows = (Panel.describe(m, View.CARD, at).content as Content.Rows).rows
                rows.single { it.key == "LOST" }.value to Panel.describe(m, null, at).bay
            }
        assertEquals("NOT IN THE LAST MINUTE", lost(emptyList(), model.reader.card).first)
        assertEquals("1 TIME IN THE LAST MINUTE", lost(listOf(at - 1_000), model.reader.card).first)
        val (value, bay) = lost(listOf(at - 3_000, at - 2_000), CardState.Looking(at))
        assertEquals("2 TIMES IN THE LAST MINUTE", value)
        assertEquals("LOST 2 TIMES IN THE LAST MINUTE", bay.line1)
        assertEquals("NOT LOST IN THE LAST MINUTE", lost(emptyList(), CardState.Looking(at)).second.line1)
    }

    /** Never paired, PLACE THE CARD says what pairing adds; its foot says what the mark is. */
    @Test
    fun theFirstLaunchSaysWhatPairingAdds() {
        val first = plate(Scene.FIRST).content as Content.Message
        assertEquals("PLACE THE CARD", first.title)
        assertTrue(
            first.text,
            first.text.endsWith(
                " To send the card commands, pair with ApduStudio on a PC first: the key below." +
                    " ApduStudio is free for Windows, macOS and Linux, at ialto.github.io/apdustudio.",
            ),
        )
        assertEquals("THE MARK IS WHERE THIS PHONE SAYS ITS ANTENNA IS", first.foot)
        // Once paired, it no longer says so.
        val at = Demo.stillAt(Scene.FIRST)
        val paired = Demo.model(Scene.FIRST, at).copy(link = LinkState.None("DESKTOP-1"))
        val m = Panel.describe(paired, null, at).content as Content.Message
        assertFalse(m.text, m.text.contains("pair with"))
        assertFalse(m.text, m.text.contains("ialto.github.io"))
    }

    /** A card on a phone never paired: LIVE says what the phone shows of it, what it can't do, and the key that pairs. */
    @Test
    fun aCardBeforeAnyPcSaysWhatThePhoneShowsOfIt() {
        val p = plate(Scene.READY, View.LIVE)
        val m = p.content as Content.Message
        assertEquals("READY FOR A PC", m.title)
        assertEquals(
            "This phone is ready as a reader. Until you link it to ApduStudio on your PC, it shows only what the card said on arriving," +
                " and the phone’s own limits: it reads nothing stored on the card, and can’t pay with it or copy it.",
            m.text,
        )
        assertEquals("TO SEND THE CARD COMMANDS, PAIR: THE KEY BELOW", m.foot)
        assertEquals(MainAction.PAIR, p.main.action)
    }

    /** HELP says where to get ApduStudio before how to pair with it. */
    @Test
    fun pairingsHelpSaysWhereToGetApduStudio() {
        val rows = plate(Scene.PCS, View.HELP).content as Content.Rows
        assertEquals("PAIR A PC", rows.title)
        assertEquals(
            "No ApduStudio yet? It is free for Windows, macOS and Linux, at ialto.github.io/apdustudio.\n\n" +
                Panel.PAIR_ONLY + " The camera is asked for only when you scan.",
            rows.note,
        )
    }

    /** The long command's words, and the pairing code named so on the key and in HELP. */
    @Test
    fun aLongCommandAndTheCodeAreSaidPlainly() {
        assertEquals("THE CARD IS WORKING: DON’T MOVE THE PHONE", plate(Scene.HOLD).exchange().meaning)
        assertEquals("THE PAIRING CODE ON THE PC", plate(Scene.PCS).main.sub)
        val help = plate(Scene.PCS, View.HELP).content as Content.Rows
        assertEquals("SCAN THE PAIRING CODE IT SHOWS", help.rows[2].value)
    }

    /** The status line names the part that gives way first, the PC's name. */
    @Test
    fun thePcsNameIsWhatTheStatusLineCuts() {
        assertEquals("DESKTOP-1", plate(Scene.LIVE).statusCut)
        assertEquals("DESKTOP-1", plate(Scene.LINKING).statusCut)
        assertNull(plate(Scene.FIRST).statusCut)
    }

    @Test
    fun figuresAreWrittenAsTheDisplayWritesThem() {
        assertEquals("6.1", Panel.ms(6.1))
        assertEquals("431", Panel.ms(431.0))
        // One unit per command as it runs and ends: milliseconds under a second, then seconds, four digits at most.
        assertEquals(Panel.Time("999", "MS", "999 milliseconds"), Panel.time(999.4))
        assertEquals(Panel.Time("1.00", "S", "1.00 seconds"), Panel.time(999.6))
        assertEquals("1.42 S", Panel.time(1_420.0).text)
        assertEquals("12.35 S", Panel.time(12_345.0).text)
        assertEquals("99.99 S", Panel.time(99_994.0).text)
        assertEquals("100.0 S", Panel.time(99_996.0).text)
        assertEquals("123.5 S", Panel.time(123_460.0).text)
        assertEquals("9999 S", Panel.time(9_999_400.0).text)
        assertEquals("65\u00A0279", Panel.count(65_279))
        assertEquals("4\u00A0096", Panel.count(4_096))
        assertEquals("999", Panel.count(999))
        assertEquals("007", Panel.counter(7))
    }

    @Test
    fun longAnswersShowTheirFirstBytesAndTheirCount() {
        val text = Panel.bytes(ByteArray(4096) { it.toByte() })
        assertTrue(text.startsWith("00 01 02 03"))
        assertTrue(text.endsWith("… 4\u00A0096 BYTES"))
        assertEquals("01 02", Panel.bytes(Hex.parse("01 02")))
    }

    @Test
    fun nfcAbsentPhone() {
        val model = ReaderModel(ReaderStatus(power = NfcPower.ABSENT), Demo.phone)
        val m = Panel.describe(model, null, 0).content as Content.Message
        assertEquals("NO NFC", m.title)
    }

    /** A code off the local network says what to scan instead, as one that isn't a code. */
    @Test
    fun aCodeOffTheLocalNetworkSaysWhatToScan() {
        val step = Told.NOT_A_CODE.text.substringAfter(": ")
        assertTrue(Told.NOT_LOCAL.text, Told.NOT_LOCAL.text.endsWith(": $step"))
        assertTrue(Told.NOT_LOCAL.text, Told.NOT_LOCAL.text.contains("ApduStudio never makes such a code"))
    }

    /** A control of ApduStudio's window, named in a sentence, is quoted, the same way in every text. */
    @Test
    fun theWindowsControlsAreQuotedInSentences() {
        val pc = "DESKTOP-1"
        val texts = listOf(
            Told.NOT_A_CODE, Told.NOT_LOCAL, Told.NO_PAIRING, Told.otherKey(pc), Told.unreachablePairing(listOf("192.168.1.30")),
            Told.unreachable(pc), Told.closedBy(pc),
        ).map { it.text } + listOfNotNull(
            (plate(Scene.LIVE, View.PHONE).content as Content.Rows).note,
            (Panel.describe(Demo.model(Scene.PAIR, later), null, later).content as Content.Rows).note,
        )
        val controls = listOf("Pair a phone...", "New identity...", "Listen for the paired phones", "Time a card has for each command")
        var quoted = 0
        for (text in texts) for (control in controls) {
            var at = text.indexOf(control)
            while (at >= 0) {
                val end = at + control.length
                val word = (at == 0 || !text[at - 1].isLetter()) && (end == text.length || !text[end].isLetter())
                if (word) {
                    assertTrue("$control in: $text", text.getOrNull(at - 1) == '“' && text.getOrNull(end) == '”')
                    quoted++
                }
                at = text.indexOf(control, end)
            }
        }
        assertTrue("$quoted", quoted >= 8)
        // The buttons of the window's question, which share their words with the sentence's verbs.
        assertTrue(texts.last(), texts.last().contains("Choose “Pair” there only if it is this one, all four groups, and “No” otherwise."))
    }

    /** A notice that sends to Android's settings says so once, by its foot. */
    @Test
    fun androidsSettingsAreNamedOnce() {
        for (notice in listOf(LinkFeed.notice(Told.LOCAL_NETWORK), LinkFeed.NO_CAMERA)) {
            val m = Panel.describe(Demo.model(Scene.PROBE, later).copy(notice = notice), View.LIVE, later).content as Content.Message
            val said = Regex("android’s settings", RegexOption.IGNORE_CASE).findAll(m.text + " " + m.foot).count()
            assertEquals(m.title, 1, said)
        }
    }

    /** Only what the phone knows of a lost card, a time out's time listed as such, a command's line only for a name. */
    @Test
    fun aFaultSaysOnlyWhatIsKnown() {
        val at = Demo.stillAt(Scene.LOST)
        val model = Demo.model(Scene.LOST, at)
        val f = model.fault!!
        fun fault(name: String, timeout: Int?, after: Long, shortened: Boolean = false) =
            Panel.describe(model.copy(fault = Fault(f.number, name, f.command, timeout, after, f.atMs, shortened)), null, at).exchange()
        // Found gone as the command began, as when nothing could reach the card: not "0.00 S INTO" it.
        assertEquals("THE PHONE LOST THE CARD AS THE COMMAND BEGAN", fault("GET DATA", null, 3).origin)
        assertEquals("THE PHONE LOST THE CARD 0.01 S INTO THE COMMAND", fault("GET DATA", null, 5).origin)
        // A time out, listed: the time it had under its name, not "WHAT HAPPENED: IT HAD 10.00 S".
        val timedOut = fault("GET DATA", 10_000, 10_004)
        assertEquals("TIME IT HAD", timedOut.originKey)
        assertEquals("10.00 S", timedOut.listedOrigin)
        assertEquals("IT HAD 10.00 S", timedOut.origin)
        assertEquals("1.57 S, SHORTENED AFTER A FAILED COMMAND", fault("GET DATA", 1_568, 1_570, shortened = true).listedOrigin)
        assertEquals("WHAT HAPPENED", fault("GET DATA", null, 390).originKey)
        assertNull(fault("GET DATA", null, 390).listedOrigin)
        // A command with no name of its own has no line for it.
        assertNull(fault("", null, 390).commandName)
    }
}
