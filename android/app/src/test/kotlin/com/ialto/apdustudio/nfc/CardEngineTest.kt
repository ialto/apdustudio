// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.CardMessage
import com.ialto.apdustudio.link.CardWord
import com.ialto.apdustudio.link.Cause
import com.ialto.apdustudio.link.Codec
import com.ialto.apdustudio.link.Command
import com.ialto.apdustudio.link.From
import com.ialto.apdustudio.link.Limits
import com.ialto.apdustudio.link.Message
import com.ialto.apdustudio.link.Outcome
import com.ialto.apdustudio.link.ReaderMessage
import com.ialto.apdustudio.link.ReaderState
import com.ialto.apdustudio.link.Reset
import com.ialto.apdustudio.link.Response
import com.ialto.apdustudio.link.Show
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch

/** The card side of the link (phone-link.md §8 to §10), on the transcripts' fake card and clock. */
@OptIn(ExperimentalCoroutinesApi::class)
class CardEngineTest {
    private val nfc = FakeNfc()
    private val heard = mutableListOf<Message>()
    private val events = mutableListOf<CardEvent>()

    /** An engine whose app is on the screen, with [card] on the phone, heard from its start. */
    private fun TestScope.engine(
        card: FieldCard? = FieldCard.typeA(),
        keptLimits: Limits? = null,
        presenceMs: Long = CardEngine.PRESENCE_MS,
        wary: ((CardEngine.Wary) -> Unit)? = null,
    ): CardEngine {
        card?.let(nfc::arrives)
        val engine = CardEngine(
            backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 }, firstNumber = 1041, keptLimits = keptLimits, presenceMs = presenceMs, wary = wary,
        )
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { engine.events.collect { events += it } }
        engine.resumed()
        runCurrent()
        // A card laid is told once it settled (§8.2).
        if (card != null) settle()
        engine.attach { heard += it }
        return engine
    }

    /** The time a card laid takes to be told. */
    private fun TestScope.settle() {
        advanceTimeBy(CardEngine.SETTLE_MS)
        runCurrent()
    }

    /** What the engine said since the last call. */
    private fun said(): List<Message> = heard.toList().also { heard.clear() }

    private fun b(hex: String) = Bytes.parse(hex)!!

    private fun command(apdu: String, card: Long = 1041, timeout: Int = 5000, id: Long = 1, reading: Boolean = false) =
        Command(id, card, b(apdu), timeout, Show("", true, From.PERSON, false, id), reading = reading)

    private fun typeAIn(number: Long, cause: Cause) = CardMessage(
        CardWord.IN, number, cause, Tech.A, b("08 A1 23 45"), atr = b("3B 84 80 01 41 50 44 55 05"), historical = b("41 50 44 55"),
        atqa = b("04 00"), sak = b("20"), limits = Limits(65_279, true),
    )

    private val select = "00 A4 04 00 06 F0 41 50 44 55 01 00"
    private val answer = "6F 08 84 06 F0 41 50 44 55 01 90 00"

    @Test
    fun aLinkHearsTheReaderThenTheCardWithItsAtr() = runTest {
        engine()
        assertEquals(listOf(ReaderMessage(ReaderState.READY), typeAIn(1041, Cause.ARRIVED)), said())
    }

    @Test
    fun aTypeBCardHasNoHistoricalBytesAndAnAtrOfEight() = runTest {
        engine(FieldCard(Tech.B, "A1 23 45 67", applicationData = "41 50 44 55", protocolInfo = "00 81 71"))
        val card = said().last() as CardMessage
        assertEquals(CardWord.IN, card.state)
        assertEquals(b("41 50 44 55"), card.applicationData)
        assertEquals(b("00 81 71"), card.protocolInfo)
        assertEquals(null, card.historical)
        assertEquals(null, card.atqa)
        assertEquals(Hex.format(Pcsc.atrTypeB(Hex.parse("41 50 44 55"), Hex.parse("00 81 71"))), card.atr.toString())
    }

    /** The optional facts (§6.1): sent when Android gives them, left out rather than empty. */
    @Test
    fun theOptionalFactsAreSentWhenAndroidGivesThem() = runTest {
        val typeB = FieldCard(
            Tech.B, "1A 2B 3C 4D", applicationData = "A1 23 45 67", protocolInfo = "00 81 71", hiLayerResponse = "A1 23",
            storage = setOf(StorageClass.MIFARE_ULTRALIGHT, StorageClass.MIFARE_CLASSIC),
        )
        engine(typeB)
        val card = said().last() as CardMessage
        assertEquals(b("A1 23"), card.hiLayerResponse)
        // In the protocol's order, whatever order Android gives.
        assertEquals(listOf(StorageClass.MIFARE_CLASSIC, StorageClass.MIFARE_ULTRALIGHT), card.storageClasses)
        val line = Codec.write(card)
        assertTrue(line, line.endsWith(""","hi_layer_response":"A1 23","storage_classes":["mifare_classic","mifare_ultralight"]}"""))
    }

    @Test
    fun anEmptyHigherLayerResponseAndNoStorageClassAreLeftOut() = runTest {
        engine(FieldCard(Tech.B, "1A 2B 3C 4D", applicationData = "A1 23 45 67", protocolInfo = "00 81 71", hiLayerResponse = ""))
        val line = Codec.write(said().last())
        assertFalse(line, "hi_layer_response" in line)
        assertFalse(line, "storage_classes" in line)
    }

    /** The card is checked once a second: a card gone is out after a second. */
    @Test
    fun aCardGoneIsOutAtTheNextCheck() = runTest {
        engine()
        said()
        nfc.leaves()
        advanceTimeBy(999)
        assertEquals(emptyList<Message>(), said())
        advanceTimeBy(2)
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041)), said())
    }

    /** A debug build may check less often ([Tuning]): a card gone is out at its next check, not before. */
    @Test
    fun aDebugBuildCanCheckTheCardLessOften() = runTest {
        engine(presenceMs = 3_000)
        said()
        nfc.leaves()
        advanceTimeBy(2_999)
        assertEquals(emptyList<Message>(), said())
        advanceTimeBy(2)
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041)), said())
    }

    /** A card laid is told once it stayed half a second (§8.2): to the links, the faceplate and the sound. */
    @Test
    fun aCardLaidIsToldOnceItSettled() = runTest {
        val engine = engine(card = null)
        said()
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        advanceTimeBy(CardEngine.SETTLE_MS - 1)
        assertEquals(emptyList<Message>(), said())
        assertEquals(CardState.None, engine.status.value.card)
        assertEquals(emptyList<CardEvent>(), events)
        advanceTimeBy(2)
        assertEquals(listOf<Message>(typeAIn(1041, Cause.ARRIVED)), said())
        assertEquals(0L, (engine.status.value.card as CardState.InPlace).sinceMs)
        assertEquals(listOf(CardEvent.ARRIVED), events)
    }

    /** A card not told yet is none a PC can name: a command or a reset to its number finds no card. */
    @Test
    fun aCardNotToldYetTakesNoCommand() = runTest {
        val engine = engine(card = null)
        val card = FieldCard.typeA()
        nfc.arrives(card)
        runCurrent()
        assertEquals(Response(1, Outcome.NO_CARD, null, 0), engine.command(command(select)))
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.reset(Reset(2, 1041)))
        settle()
        card.will(Will("answer", select, answer))
        assertEquals(Outcome.OK, engine.command(command(select, id = 3)).outcome)
    }

    /**
     * Laying a card, it may be found and lost within a second: gone before it settled, it reaches
     * no PC, counts no loss and makes no sound, and the card found next takes its number.
     */
    @Test
    fun aCardFoundAndLostAsItIsLaidReachesNoPc() = runTest {
        val engine = engine(card = null)
        said()
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        advanceTimeBy(200)
        nfc.leaves()
        advanceTimeBy(CardEngine.SETTLE_MS)
        assertEquals(emptyList<Message>(), said())
        assertEquals(CardState.None, engine.status.value.card)
        assertEquals(emptyList<Long>(), engine.status.value.losses)
        assertEquals(emptyList<CardEvent>(), events)
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        settle()
        assertEquals(listOf<Message>(typeAIn(1041, Cause.ARRIVED)), said())
    }

    /**
     * A card in place found again is out at once, then told again once it settled; the faceplate
     * looks for it meanwhile, and counts no loss. A link that comes meanwhile hears it once told.
     */
    @Test
    fun aCardFoundAgainSettlesBeforeItIsToldAgain() = runTest {
        val engine = engine()
        said()
        nfc.found(nfc.card!!)
        runCurrent()
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(CardState.Looking::class, engine.status.value.card::class)
        val late = mutableListOf<Message>()
        engine.attach { late += it }
        assertEquals(listOf<Message>(ReaderMessage(ReaderState.READY)), late)
        settle()
        assertEquals(listOf<Message>(typeAIn(1042, Cause.ARRIVED)), said())
        assertEquals(listOf<Message>(ReaderMessage(ReaderState.READY), typeAIn(1042, Cause.ARRIVED)), late)
        assertEquals(CardState.InPlace::class, engine.status.value.card::class)
        assertEquals(emptyList<Long>(), engine.status.value.losses)
    }

    /**
     * A card in place found again, then lifted before it settled, is lost as a card lifted is:
     * counted and heard, its connection having ended. Found again twice, the same.
     */
    @Test
    fun aCardFoundAgainThenLiftedIsLost() = runTest {
        val engine = engine()
        said()
        nfc.found(nfc.card!!)
        runCurrent()
        nfc.found(nfc.card!!)
        runCurrent()
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(emptyList<Long>(), engine.status.value.losses)
        nfc.leaves()
        val lostAt = testScheduler.currentTime + CardEngine.SETTLE_MS
        settle()
        assertEquals(emptyList<Message>(), said())
        assertEquals(CardState.Looking(lostAt), engine.status.value.card)
        assertEquals(listOf(lostAt), engine.status.value.losses)
        assertEquals(listOf(CardEvent.ARRIVED, CardEvent.LOST), events)
    }

    /** Storage cards are told as any card, with their own fields and `max_frame`, and numbers that follow (§6.1, §8.2). */
    @Test
    fun storageCardsAreToldAndNumbersFollow() = runTest {
        val engine = engine(FieldCard(Tech.F, "F0 41 A1 23 45 67 89 AB", pmm = "A1 23 45 67 89 AB CD EF", systemCode = "A1 23", isoDep = false))
        said()
        nfc.leaves()
        engine.checkPresence()
        nfc.arrives(FieldCard(Tech.V, "A1 23 45 67 89 AB 41 F0", dsfid = "00", responseFlags = "00", isoDep = false))
        runCurrent()
        settle()
        assertEquals(
            listOf(
                CardMessage(CardWord.OUT, 1041),
                CardMessage(
                    CardWord.IN, 1042, Cause.ARRIVED, Tech.V, uid = b("A1 23 45 67 89 AB 41 F0"),
                    atr = b("3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63"), dsfid = b("00"), responseFlags = b("00"),
                    limits = Limits(283, true), maxFrame = 253,
                ),
            ),
            said(),
        )
        // The phone answers it itself: nothing reaches the card for GET DATA.
        assertEquals(Response(1, Outcome.OK, b("A1 23 45 67 89 AB 41 F0 90 00"), 0), engine.command(command("FF CA 00 00 00", card = 1042)))
        // A command that isn't of class FF: refused as a PC/SC reader refuses it, still nothing sent.
        assertEquals(Response(2, Outcome.OK, b("68 00"), 0), engine.command(command(select, card = 1042, id = 2)))
    }

    @Test
    fun aCommandGoesWithItsNfcTimeoutAndIsTimed() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        assertEquals(Response(1, Outcome.OK, b(answer), 18_000), engine.command(command(select)))
        assertEquals(listOf(select to 5068), card.sent)
    }

    @Test
    fun classFfIsAnsweredByThePhoneAndNeverReachesTheCard() = runTest {
        val engine = engine()
        assertEquals(Response(1, Outcome.OK, b("08 A1 23 45 90 00"), 0), engine.command(command("FF CA 00 00 00")))
        assertEquals(Response(2, Outcome.OK, b("41 50 44 55 90 00"), 0), engine.command(command("FF CA 01 00 00", id = 2)))
    }

    @Test
    fun aCommandTooLongIsRefusedUnsent() = runTest {
        val engine = engine(FieldCard(Tech.A, "08 A1 23 45", atqa = "04 00", sak = "20", historical = "", maxCommand = 261, extended = false))
        assertEquals(Outcome.TOO_LONG, engine.command(command("00 B0 00 00 00 01 00")).outcome)
        // 300 bytes, of no case (§9.2): longer than the card's 261.
        val long = "00 D6 00 00 " + List(296) { "2A" }.joinToString(" ")
        assertEquals(Outcome.TOO_LONG, engine.command(command(long)).outcome)
    }

    /** A command that crossed the phone's `card` messages reaches no card (§9.1). */
    @Test
    fun aCommandForAnotherActivationIsStaleAndWithoutACardNoCard() = runTest {
        val engine = engine()
        assertEquals(Response(1, Outcome.STALE, null, 0), engine.command(command(select, card = 1040)))
        nfc.leaves()
        engine.checkPresence()
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.command(command(select, id = 2)))
    }

    /** The faceplate, linked or not: the card in place, then looked for once it left, with the losses of the last minute. */
    @Test
    fun theFaceplateSeesTheCardInPlaceThenLookingForIt() = runTest {
        val engine = engine()
        advanceTimeBy(5_000)
        val placed = engine.status.value
        assertTrue(placed.readerMode)
        val inPlace = placed.card as CardState.InPlace
        assertEquals(Tech.A, inPlace.info.facts.tech)
        assertEquals("08 A1 23 45", Hex.format(inPlace.info.facts.uid))
        assertEquals("04 00", Hex.format(inPlace.info.facts.atqa!!))
        assertEquals("3B 84 80 01 41 50 44 55 05", Hex.format(inPlace.info.atr))
        assertEquals("41 50 44 55", Hex.format(inPlace.info.facts.historical!!))
        assertEquals(0L, inPlace.sinceMs)
        assertEquals(NfcLimits(65_279, true, 618), placed.limits)
        assertEquals(listOf(CardEvent.ARRIVED), events)

        // Reset: the card is in place since it came.
        engine.reset(Reset(1, 1041))
        assertEquals(0L, (engine.status.value.card as CardState.InPlace).sinceMs)

        nfc.leaves()
        val lostAt = testScheduler.currentTime
        engine.checkPresence()
        val lost = engine.status.value
        assertEquals(CardState.Looking(lostAt), lost.card)
        assertEquals(listOf(lostAt), lost.losses)
        // The phone's limits stay, for the PHONE page.
        assertEquals(NfcLimits(65_279, true, 618), lost.limits)
        assertEquals(listOf(CardEvent.ARRIVED, CardEvent.LOST), events)

        nfc.arrives(FieldCard.typeA())
        runCurrent()
        advanceTimeBy(61_000)
        nfc.leaves()
        engine.checkPresence()
        // A loss is counted for a minute.
        assertEquals(listOf(testScheduler.currentTime), engine.status.value.losses)
    }

    @Test
    fun aStorageCardIsInPlaceAndLostAsAnyCard() = runTest {
        val engine = engine(FieldCard(Tech.F, "F0 41 A1 23 45 67 89 AB", pmm = "A1 23 45 67 89 AB CD EF", systemCode = "A1 23", isoDep = false, maxFrame = 255, timeLimit = 255))
        val info = (engine.status.value.card as CardState.InPlace).info
        assertEquals(Served.NFC_F, info.facts.served)
        assertEquals("A1 23", Hex.format(info.facts.systemCode!!))
        assertEquals("3B 8F 80 01 80 4F 0C A0 00 00 03 06 11 00 3B 00 00 00 00 42", Hex.format(info.atr))
        assertEquals(FrameLimits(255, 255), info.frames)
        assertEquals(null, info.limits)
        // The phone's limits are ISO-DEP's: a storage card's go in its `card` message only (§6.1).
        assertEquals(null, engine.status.value.limits)
        assertEquals(null, engine.limits.value)
        nfc.leaves()
        engine.checkPresence()
        assertEquals(CardState.Looking(testScheduler.currentTime), engine.status.value.card)
        assertEquals(listOf(testScheduler.currentTime), engine.status.value.losses)
        assertEquals(listOf(CardEvent.ARRIVED, CardEvent.LOST), events)
    }

    /** A card found that doesn't connect: reader mode off and on once, then the faceplate says so; nothing goes to the link. */
    @Test
    fun aCardThatDoesntConnectIsUnreachable() = runTest {
        val engine = engine(FieldCard.typeA().let { FieldCard(it.tech, it.uid, atqa = "04 00", sak = "20", connects = false) })
        assertEquals(2, nfc.enables)
        assertEquals(CardState.Unreachable, engine.status.value.card)
        assertEquals(listOf<Message>(ReaderMessage(ReaderState.READY)), said())
    }

    /** The phone's limits, kept from an earlier run, go to the link before any card (§6.1). */
    @Test
    fun keptLimitsAreTheLinksUntilACardGivesThem() = runTest {
        val engine = engine(card = null, keptLimits = Limits(261, false))
        assertEquals(Limits(261, false), engine.limits.value)
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        assertEquals(Limits(65_279, true), engine.limits.value)
    }

    /**
     * A transceive that blocks a real thread, as the NFC service can, ends at its deadline
     * through [NfcCalls], and leaves the engine free: the next request isn't held behind it.
     */
    @Test
    fun aTransceiveBlockingARealThreadIsStuckAtItsDeadline() = runTest {
        val engine = engine(card = null)
        val calls = NfcCalls("nfc-test")
        val never = CountDownLatch(1)
        val port = object : TagPort, IsoDepPort {
            override suspend fun isPresent() = true
            override fun close() = Unit
            override suspend fun connect() = Unit
            override val maxTransceiveLength = 261
            override val extended = false
            override val defaultTimeoutMs = 618
            override suspend fun transceive(apdu: ByteArray, nfcTimeoutMs: Int): ByteArray = calls.run {
                never.await()
                ByteArray(0)
            }
        }
        val facts = CardFacts(Tech.A, Hex.parse("08 A1 23 45"), Hex.parse("04 00"), Hex.parse("20"), historical = Hex.parse("41 50 44 55"))
        nfc.report(FoundCard(facts, tag = port, isoDep = port))
        runCurrent()
        settle()
        said()
        // The NFC timeout, 106 ms, and 2 s past it (§9.3).
        assertEquals(Response(1, Outcome.NFC_STUCK, null, 2_106_000), engine.command(command("00 B0 00 00 10", timeout = 100)))
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), ReaderMessage(ReaderState.NFC_STUCK)), said())
        // The engine's lock is free: the next request is answered at once.
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.reset(Reset(2, 1041)))
        never.countDown()
    }

    /** A cancel ends a command still waiting behind a presence check at once (§9.4). */
    @Test
    fun aCancelEndsACommandWaitingBehindAPresenceCheckAtOnce() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.presenceMs = 4_000
        advanceTimeBy(1_001)
        val start = testScheduler.currentTime
        val waiting = async { engine.command(command(select)) }
        runCurrent()
        engine.cancel()
        runCurrent()
        assertEquals(Response(1, Outcome.CANCELLED, null, 0), waiting.await())
        assertEquals(start, testScheduler.currentTime)
        assertTrue(card.sent.isEmpty())
    }

    /** A storage card is activated again by a reset, as any card (§10.2). */
    @Test
    fun aStorageCardIsResetAsAnyCard() = runTest {
        val engine = engine(FieldCard(Tech.F, "F0 41 A1 23 45 67 89 AB", pmm = "A1 23 45 67 89 AB CD EF", systemCode = "A1 23", isoDep = false))
        said()
        val enables = nfc.enables
        assertEquals(Outcome.OK, engine.reset(Reset(1, 1041)).outcome)
        assertEquals(enables + 1, nfc.enables)
        assertEquals(listOf(1042L to Cause.RESET), said().filterIsInstance<CardMessage>().map { it.card to it.cause })
    }

    private fun ultralight() = FieldCard(Tech.A, "08 B2 34 56 78 9A BC", atqa = "44 00", sak = "00", isoDep = false, ultralight = UltralightType.ULTRALIGHT)

    private val pages = "10 11 12 13 14 15 16 17 18 19 1A 1B 1C 1D 1E 1F"

    private fun classic() = FieldCard(Tech.A, "08 A1 23 45", atqa = "04 00", sak = "08", isoDep = false, classic = ClassicFacts(ClassicType.CLASSIC, 1_024, 64))

    private fun nfcF() = FieldCard(Tech.F, "F0 41 A1 23 45 67 89 AB", pmm = "A1 23 45 67 89 AB CD EF", systemCode = "A1 23", isoDep = false)

    private fun nfcV() = FieldCard(Tech.V, "A1 23 45 67 89 AB 41 F0", dsfid = "00", responseFlags = "00", isoDep = false)

    /** Commands 1 and 2: a key loaded under number 0, then sector 1 authenticated with it. */
    private suspend fun authenticated(engine: CardEngine, card: FieldCard) {
        assertEquals(b("90 00"), engine.command(command("FF 82 00 00 06 A1 23 45 67 89 AB")).answer)
        card.will(Will("answer", us = 8_400, call = "authenticate", args = mapOf("sector" to "1", "key_type" to "A", "key" to "A1 23 45 67 89 AB")))
        assertEquals(b("90 00"), engine.command(command("FF 86 00 00 05 01 00 04 60 00", id = 2)).answer)
    }

    /**
     * A storage card's calls share the command's NFC timeout: once it has passed, no other call,
     * and the phone answers `6F 00`, the card still there, never a time out (§9.3).
     */
    @Test
    fun aStorageCommandMakesNoCallOnceItsTimeHasPassed() = runTest {
        val card = ultralight()
        val engine = engine(card)
        said()
        // 32 bytes, two reads of 4 pages; a timeout of 100 ms gives an NFC timeout of 110.
        card.will(Will("answer", answer = pages, us = 120_000, call = "read_pages", args = mapOf("page" to "4")))
        val enables = nfc.enables
        val response = engine.command(command("FF B0 00 04 20", timeout = 100))
        assertEquals(Outcome.OK, response.outcome)
        assertEquals(b("6F 00"), response.answer)
        assertEquals(120_000L, response.us)
        runCurrent()
        assertEquals(emptyList<Message>(), said())
        assertEquals(enables, nfc.enables)
    }

    /**
     * A storage call that fails as late as the NFC timeout is judged by the card's presence alone:
     * the card there, `6F 00`; gone, lost, and reader mode off and on once, for a card that only
     * kept silent (§9.3).
     */
    @Test
    fun aStorageCallThatFailsLateIsJudgedByThePresenceAlone() = runTest {
        val card = ultralight()
        val engine = engine(card)
        said()
        val enables = nfc.enables
        // A timeout of 100 ms: an NFC timeout of 110; each call fails at 105.
        card.will(Will("fail", us = 105_000, call = "read_pages", args = mapOf("page" to "4")))
        val there = engine.command(command("FF B0 00 04 10", timeout = 100))
        assertEquals(Outcome.OK, there.outcome)
        assertEquals(b("6F 00"), there.answer)
        runCurrent()
        assertEquals(emptyList<Message>(), said())
        assertEquals(enables, nfc.enables)
        card.will(Will("lose", us = 105_000, call = "read_pages", args = mapOf("page" to "4")))
        assertEquals(Outcome.LOST, engine.command(command("FF B0 00 04 10", timeout = 100, id = 2)).outcome)
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        runCurrent()
        assertEquals(enables + 1, nfc.enables)
    }

    /** A storage card lost well within the NFC timeout is lost, and reader mode stays as it is (§9.3). */
    @Test
    fun aStorageCardLostEarlyIsNotLookedForAgain() = runTest {
        val card = ultralight()
        val engine = engine(card)
        said()
        val enables = nfc.enables
        card.will(Will("lose", us = 20_000, call = "read_pages", args = mapOf("page" to "4")))
        assertEquals(Outcome.LOST, engine.command(command("FF B0 00 04 10", timeout = 100)).outcome)
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        runCurrent()
        assertEquals(enables, nfc.enables)
    }

    /** While a sector is authenticated, the phone's own check leaves the card alone, till 30 s after the last command (§8.2). */
    @Test
    fun aSectorAuthenticatedHoldsThePresenceCheck() = runTest {
        val card = classic()
        val engine = engine(card)
        assertEquals(b("90 00"), engine.command(command("FF 82 00 00 06 A1 23 45 67 89 AB")).answer)
        card.will(Will("answer", us = 8_400, call = "authenticate", args = mapOf("sector" to "1", "key_type" to "A", "key" to "A1 23 45 67 89 AB")))
        assertEquals(b("90 00"), engine.command(command("FF 86 00 00 05 01 00 04 60 00", id = 2)).answer)
        val checks = card.presenceChecks
        advanceTimeBy(29_900)
        assertEquals(checks, card.presenceChecks)
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** During a transparent session the phone's own check leaves the card alone; it checks again once the session ends (§8.2, §8.7). */
    @Test
    fun aTransparentSessionHoldsThePresenceCheck() = runTest {
        val card = nfcF()
        val engine = engine(card)
        assertEquals(b("C0 03 00 90 00 90 00"), engine.command(command("FF C2 00 00 02 81 00")).answer)
        val checks = card.presenceChecks
        advanceTimeBy(20_000)
        assertEquals(checks, card.presenceChecks)
        assertEquals(b("C0 03 00 90 00 90 00"), engine.command(command("FF C2 00 00 02 82 00", id = 2)).answer)
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** After a transparent exchange outside a session, whose frames often go in pairs, the check waits 3 s (§8.2). */
    @Test
    fun aTransparentExchangeHoldsThePresenceCheckForAWhile() = runTest {
        val card = nfcF()
        val engine = engine(card)
        card.will(Will("answer", answer = "2A 00", call = "transceive", args = mapOf("frame" to "A1 23")))
        assertEquals(b("C0 03 00 90 00 97 02 2A 00 90 00"), engine.command(command("FF C2 00 01 04 95 02 A1 23 00")).answer)
        val checks = card.presenceChecks
        advanceTimeBy(2_900)
        assertEquals(checks, card.presenceChecks)
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** The sector authenticated goes with the link, as the keys do: on the next one, its blocks give 69 82, with no call (§8.5). */
    @Test
    fun theSectorAuthenticatedGoesWithTheLink() = runTest {
        val card = classic()
        val engine = engine(card)
        val detach = engine.attach { }
        assertEquals(b("90 00"), engine.command(command("FF 82 00 00 06 A1 23 45 67 89 AB")).answer)
        card.will(Will("answer", us = 8_400, call = "authenticate", args = mapOf("sector" to "1", "key_type" to "A", "key" to "A1 23 45 67 89 AB")))
        assertEquals(b("90 00"), engine.command(command("FF 86 00 00 05 01 00 04 60 00", id = 2)).answer)
        detach()
        engine.attach { }
        assertEquals(b("69 82"), engine.command(command("FF B0 00 04 10", id = 3)).answer)
        // And the phone checks the card again.
        val checks = card.presenceChecks
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** Once the phone's own check runs again, it may have started the card anew: the sector goes, and its blocks give 69 82, with no call (§8.5). */
    @Test
    fun theSectorGoesOnceThePhonesOwnCheckRuns() = runTest {
        val card = classic()
        val engine = engine(card)
        authenticated(engine, card)
        val checks = card.presenceChecks
        advanceTimeBy(31_000)
        assertTrue(card.presenceChecks > checks)
        assertEquals(b("69 82"), engine.command(command("FF B0 00 04 10", id = 3)).answer)
    }

    /** A failed write forgets the sector, as any failed call does: the next read of it gives 69 82, with no call (§8.5). */
    @Test
    fun aFailedClassicWriteForgetsTheSector() = runTest {
        val card = classic()
        val engine = engine(card)
        authenticated(engine, card)
        val data = "00 11 22 33 44 55 66 77 88 99 AA BB CC DD EE FF"
        card.will(Will("fail", us = 10_000, call = "write_block", args = mapOf("block" to "4", "data" to data)))
        assertEquals(b("6F 00"), engine.command(command("FF D6 00 04 10 $data", id = 3)).answer)
        assertEquals(b("69 82"), engine.command(command("FF B0 00 04 10", id = 4)).answer)
    }

    /**
     * The check after a failed storage call has a short deadline: with no answer within it, the
     * card is out and looked for again, and the command ends inside ApduStudio's deadline (§9.3).
     */
    @Test
    fun aCheckAfterAFailedStorageCallThatDoesNotAnswerEndsTheCommandInTime() = runTest {
        val card = ultralight()
        val engine = engine(card)
        said()
        val enables = nfc.enables
        card.will(Will("fail", us = 10_000, call = "read_pages", args = mapOf("page" to "4")))
        card.presenceMs = 10_000
        val start = testScheduler.currentTime
        assertEquals(Outcome.LOST, engine.command(command("FF B0 00 04 10")).outcome)
        assertTrue(testScheduler.currentTime - start <= 10 + CardEngine.WARY_CHECK_MS)
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        runCurrent()
        assertEquals(enables + 1, nfc.enables)
    }

    /** Stop during the check after a failed call: the phone makes no other call, and the command is interrupted, without what it read (§9.4). */
    @Test
    fun aCancelDuringTheCheckAfterAFailedStorageCallMakesNoOtherCall() = runTest {
        val card = nfcV()
        val engine = engine(card)
        said()
        // 8 bytes of a card whose blocks have 4: block 0 answers, block 1 fails; Get System
        // Information would follow, which no will announces.
        card.will(Will("answer", answer = "00 41 50 44 55", us = 5_000, call = "transceive", args = mapOf("frame" to "22 20 A1 23 45 67 89 AB 41 F0 00")))
        card.will(Will("fail", us = 5_000, call = "transceive", args = mapOf("frame" to "22 20 A1 23 45 67 89 AB 41 F0 01")))
        card.presenceMs = 100
        val running = async { engine.command(command("FF B0 00 00 08")) }
        runCurrent()
        advanceTimeBy(60)
        engine.cancel()
        assertEquals(Response(1, Outcome.INTERRUPTED, null, 10_000), running.await())
        assertTrue(card.wills.isEmpty())
        assertEquals(listOf(1042L to Cause.RESET), said().filterIsInstance<CardMessage>().map { it.card to it.cause })
    }

    /** An authentication that answers after its link ended doesn't reach the next link: its sector's blocks give 69 82 there (§8.5). */
    @Test
    fun anAuthenticationThatAnswersAfterItsLinkEndedIsForgotten() = runTest {
        val card = classic()
        val engine = engine(card)
        val detach = engine.attach { }
        assertEquals(b("90 00"), engine.command(command("FF 82 00 00 06 A1 23 45 67 89 AB")).answer)
        card.will(Will("answer", us = 400_000, call = "authenticate", args = mapOf("sector" to "1", "key_type" to "A", "key" to "A1 23 45 67 89 AB")))
        val authenticating = async { engine.command(command("FF 86 00 00 05 01 00 04 60 00", id = 2)) }
        advanceTimeBy(200)
        detach()
        assertEquals(b("90 00"), authenticating.await().answer)
        engine.attach { }
        assertEquals(b("69 82"), engine.command(command("FF B0 00 04 10", id = 3)).answer)
    }

    /** A transparent session goes with its link: on the next one, the phone checks the card as usual (§8.7). */
    @Test
    fun aTransparentSessionGoesWithItsLink() = runTest {
        val card = nfcF()
        val engine = engine(card)
        val detach = engine.attach { }
        assertEquals(b("C0 03 00 90 00 90 00"), engine.command(command("FF C2 00 00 02 81 00")).answer)
        detach()
        engine.attach { }
        // A command of the next link, which holds nothing of the card.
        assertEquals(Outcome.OK, engine.command(command("FF CA 00 00 00", id = 2)).outcome)
        val checks = card.presenceChecks
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** MANAGE SESSION with an object refused changes nothing: no session starts, and the phone checks the card as usual (§8.7). */
    @Test
    fun aManageSessionWithAnObjectRefusedOpensNone() = runTest {
        val card = nfcF()
        val engine = engine(card)
        assertEquals(b("C0 03 02 6A 81 90 00"), engine.command(command("FF C2 00 00 04 81 00 83 00")).answer)
        val checks = card.presenceChecks
        advanceTimeBy(1_100)
        assertEquals(checks + 1, card.presenceChecks)
    }

    /** A call that finds the class not connected, the card there: nothing went to it, it is activated again, and the command fails (§9.3). */
    @Test
    fun aStorageCallNotConnectedIsFailedAndTheCardActivatedAgain() = runTest {
        val card = FieldCard(Tech.F, "F0 41 A1 23 45 67 89 AB", pmm = "A1 23 45 67 89 AB CD EF", systemCode = "A1 23", isoDep = false)
        val engine = engine(card)
        said()
        card.will(Will(FakeNfc.NOT_CONNECTED, call = "transceive", args = mapOf("frame" to "A1 23")))
        assertEquals(Outcome.FAILED, engine.command(command("FF C2 00 01 04 95 02 A1 23 00")).outcome)
        assertEquals(listOf(1042L to Cause.RESET), said().filterIsInstance<CardMessage>().map { it.card to it.cause })
    }

    /** Stop during a storage command: the call in flight is closed, the phone makes no other, and the card is activated again (§9.4). */
    @Test
    fun aCancelDuringAStorageCommandMakesNoOtherCall() = runTest {
        val card = ultralight()
        val engine = engine(card)
        said()
        // The first read answers as the phone closes it; the second is never made: no will announces it.
        card.will(Will("slow", answer = pages, us = 1_000_000, call = "read_pages", args = mapOf("page" to "4")))
        val running = async { engine.command(command("FF B0 00 04 20")) }
        advanceTimeBy(500)
        engine.cancel()
        assertEquals(Response(1, Outcome.INTERRUPTED, null, 1_000_000), running.await())
        assertEquals(listOf(1042L to Cause.RESET), said().filterIsInstance<CardMessage>().map { it.card to it.cause })
    }

    /** The keys LOAD KEYS loads are the link's: they go when it ends, and never show (§8.5). */
    @Test
    fun theKeysGoWithTheLink() = runTest {
        val card = FieldCard(Tech.A, "08 A1 23 45", atqa = "04 00", sak = "08", isoDep = false, classic = ClassicFacts(ClassicType.CLASSIC, 1_024, 64))
        val engine = engine(card)
        val detach = engine.attach { }
        assertEquals(b("90 00"), engine.command(command("FF 82 00 00 06 A1 23 45 67 89 AB")).answer)
        detach()
        assertEquals(b("69 84"), engine.command(command("FF 86 00 00 05 01 00 04 60 00", id = 2)).answer)
        assertEquals("Keys", Keys().apply { load(0, Hex.parse("A1 23 45 67 89 AB")) }.toString())
    }

    /** A storage card's longest command is its longest transparent exchange: one longer is refused before class FF is answered (§9.1). */
    @Test
    fun aStorageCommandTooLongIsRefused() = runTest {
        val engine = engine(ultralight())
        // max_frame 253: max_command 283. An extended command of 292 bytes.
        val long = "FF C2 00 01 00 01 1D " + List(285) { "00" }.joinToString(" ")
        assertEquals(Response(1, Outcome.TOO_LONG, null, 0), engine.command(command(long)))
    }

    @Test
    fun aCardThatLeavesIsOutWithinASecond() = runTest {
        engine()
        said()
        nfc.leaves()
        advanceTimeBy(1_001)
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
    }

    @Test
    fun aCardLostDuringACommandIsOutBeforeItsResponse() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("lose", us = 300_125))
        assertEquals(Response(1, Outcome.LOST, null, 300_000), engine.command(command(select)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
    }

    @Test
    fun aFailureWithTheCardThereChangesNothing() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("fail", us = 41_800))
        assertEquals(Response(1, Outcome.FAILED, null, 41_000), engine.command(command(select)))
        assertTrue(said().isEmpty())
    }

    /**
     * A command failed with the card still there: the card may be being lifted. For 2 s the phone
     * checks it before each command: there, the command goes; gone, it is out and the command
     * gets `no_card` at once, rather than wait its whole time. Past 2 s, no check.
     */
    @Test
    fun aCardGoneAfterAFailedCommandGetsNoCardAtOnce() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.presenceMs = 30
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        card.will(Will("answer", select, answer))
        val checked = testScheduler.currentTime
        assertEquals(Outcome.OK, engine.command(command(select, id = 2)).outcome)
        assertEquals(30, testScheduler.currentTime - checked)
        nfc.leaves()
        assertEquals(Response(3, Outcome.NO_CARD, null, 0), engine.command(command(select, id = 3)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(listOf(CardEvent.ARRIVED, CardEvent.LOST), events)
        assertEquals(1, engine.status.value.losses.size)

        // Found again, the new card has no failure to be wary of; past 2 s, neither had the old.
        nfc.arrives(card)
        runCurrent()
        settle()
        card.presenceMs = 0
        card.will(Will("answer", select, answer))
        var checks = card.presenceChecks
        assertEquals(Outcome.OK, engine.command(command(select, card = 1042, id = 4)).outcome)
        assertEquals(checks, card.presenceChecks)
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select, card = 1042, id = 5)).outcome)
        advanceTimeBy(CardEngine.WARY_MS)
        runCurrent()
        card.will(Will("answer", select, answer))
        checks = card.presenceChecks
        assertEquals(Outcome.OK, engine.command(command(select, card = 1042, id = 6)).outcome)
        assertEquals(checks, card.presenceChecks)
    }

    /** The check after a failure fails itself: the card is out, and the command, not sent, gets `no_card`. */
    @Test
    fun aCheckThatFailsAfterAFailureIsTheCardGone() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        said()
        card.presenceFails = true
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.command(command(select, id = 2)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(1, card.sent.size)
    }

    /**
     * A debug build logs a failed command, whether the card was there just after, each check of the
     * card before a command while the phone is wary of it, and how the command after it went, so
     * that a hardware test says which of them a lifted card went through.
     */
    @Test
    fun aFailedCommandAndTheChecksAfterItAreNoted() = runTest {
        val notes = mutableListOf<CardEngine.Wary>()
        val card = FieldCard.typeA()
        val engine = engine(card, wary = notes::add)
        card.presenceMs = 30
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        card.will(Will("answer", select, answer, us = 5_000))
        assertEquals(Outcome.OK, engine.command(command(select, id = 2)).outcome)
        nfc.leaves()
        assertEquals(Outcome.NO_CARD, engine.command(command(select, id = 3)).outcome)
        assertEquals(
            listOf(
                "command failed after 1 ms (io): card present, checked in 30 ms -> failed; the card is checked before each command for 2000 ms",
                "check before a command, 0 ms after the failure: present in 30 ms, the command goes",
                "that command: ok in 5 ms",
                "check before a command, 35 ms after the failure: gone in 30 ms: card out, no_card",
            ),
            notes.map(CardCount(Tuning())::wary),
        )
    }

    /**
     * The check after a failure takes past its 1 s: as after a time out, the card is out, and the
     * command, not sent, gets `no_card` at 1 s; then reader mode goes off and on, and a card still
     * there is found again and told once it settled. The NFC service isn't taken as stuck.
     */
    @Test
    fun aCheckThatStallsAfterAFailureIsTheCardOutThenFoundAgain() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        said()
        card.presenceMs = 1_500
        val start = testScheduler.currentTime
        val enables = nfc.enables
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.command(command(select, id = 2)))
        assertEquals(CardEngine.WARY_CHECK_MS, testScheduler.currentTime - start)
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(1, card.sent.size)
        card.presenceMs = 0
        runCurrent()
        assertEquals(enables + 1, nfc.enables)
        settle()
        assertEquals(listOf<Message>(typeAIn(1042, Cause.ARRIVED)), said())
        assertTrue(engine.status.value.card is CardState.InPlace)
    }

    /** ApduStudio's cancel during the check after a failure: the command isn't sent, and is `cancelled` (§9.4). */
    @Test
    fun aCancelDuringTheCheckAfterAFailureSendsNothing() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        said()
        card.presenceMs = 100
        val waiting = async { engine.command(command(select, id = 2)) }
        runCurrent()
        advanceTimeBy(50)
        engine.cancel()
        advanceTimeBy(60)
        runCurrent()
        assertEquals(Response(2, Outcome.CANCELLED, null, 0), waiting.await())
        assertTrue(said().isEmpty())
        assertEquals(1, card.sent.size)
    }

    @Test
    fun aStaleTagIsOutThenTheCardFoundAgain() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("stale", us = 1_500))
        assertEquals(Response(1, Outcome.STALE, null, 1_000), engine.command(command(select)))
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), typeAIn(1042, Cause.ARRIVED)), said())
    }

    /**
     * §9.3: for 2 s after a failed command, a command the PC marks as reading gets an NFC timeout
     * of 1.5 s and the transfer's, each one, as a card being lifted may let one through and not
     * the next. Cut, it is a time out that says the NFC timeout used: the card is out, and reader
     * mode goes off and on to find it again.
     */
    @Test
    fun aReadingCommandAfterAFailureHasAShorterNfcTimeout() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select)).outcome)
        // The select's transfer takes 68 ms: 1 568 ms rather than 5 068.
        card.will(Will("answer", select, answer, nfcTimeout = 1_568))
        assertEquals(Response(2, Outcome.OK, b(answer), 0), engine.command(command(select, id = 2, reading = true)))
        card.will(Will("hang", nfcTimeout = 1_568))
        val enables = nfc.enables
        assertEquals(Response(3, Outcome.TIMEOUT, null, 1_570_000, nfcTimeout = 1_568), engine.command(command(select, id = 3, reading = true)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(listOf(CardEvent.ARRIVED, CardEvent.LOST), events)
        runCurrent()
        assertEquals(enables + 1, nfc.enables)
    }

    /**
     * §9.3: a command the PC doesn't mark as reading keeps its whole time after a failure, so that
     * a write is never cut short; nor is a reading command's shortened outside those 2 s, nor one
     * whose time is already within 1.5 s.
     */
    @Test
    fun onlyAReadingCommandSoonAfterAFailureIsShortened() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("answer", select, answer, nfcTimeout = 5_068))
        assertEquals(Outcome.OK, engine.command(command(select, reading = true)).outcome)
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select, id = 2)).outcome)
        card.will(Will("answer", select, answer, nfcTimeout = 5_068))
        assertEquals(Outcome.OK, engine.command(command(select, id = 3)).outcome)
        card.will(Will("hang", nfcTimeout = 368))
        assertEquals(Response(4, Outcome.TIMEOUT, null, 370_000), engine.command(command(select, timeout = 300, id = 4, reading = true)))

        nfc.arrives(card)
        runCurrent()
        settle()
        card.will(Will("fail", us = 1_000))
        assertEquals(Outcome.FAILED, engine.command(command(select, card = 1042, id = 5)).outcome)
        advanceTimeBy(CardEngine.WARY_MS)
        card.will(Will("answer", select, answer, nfcTimeout = 5_068))
        assertEquals(Outcome.OK, engine.command(command(select, card = 1042, id = 6, reading = true)).outcome)
    }

    /** §9.3: a time out, the card out, and reader mode off and on once, after the response. */
    @Test
    fun aTimeOutTurnsReaderModeOffAndOn() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("hang", nfcTimeout = 368))
        val enables = nfc.enables
        assertEquals(Response(1, Outcome.TIMEOUT, null, 370_000), engine.command(command(select, timeout = 300)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        runCurrent()
        assertEquals(enables + 1, nfc.enables)
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        settle()
        assertEquals(listOf<Message>(typeAIn(1042, Cause.ARRIVED)), said())
    }

    @Test
    fun aCallThatNeverReturnsIsStuckUntilNfcGoesOffAndOn() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("freeze", nfcTimeout = 368))
        assertEquals(Response(1, Outcome.NFC_STUCK, null, 2_368_000), engine.command(command(select, timeout = 300)))
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), ReaderMessage(ReaderState.NFC_STUCK)), said())
        assertTrue(engine.status.value.notAnswering)
        assertEquals(CardState.None, engine.status.value.card)
        assertEquals(Outcome.NO_CARD, engine.command(command(select, id = 2)).outcome)
        nfc.power = NfcPower.OFF
        engine.powerChanged()
        nfc.power = NfcPower.ON
        engine.powerChanged()
        runCurrent()
        settle()
        assertEquals(listOf(ReaderMessage(ReaderState.NFC_OFF), ReaderMessage(ReaderState.READY), typeAIn(1042, Cause.ARRIVED)), said())
        assertFalse(engine.status.value.notAnswering)
    }

    /** A card that doesn't connect again after a cancel ends its activation (§9.4). */
    @Test
    fun aCardThatDoesntConnectAgainAfterACancelIsOut() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("hang", nfcTimeout = 30_068))
        val first = async { engine.command(command(select, timeout = 30_000)) }
        advanceTimeBy(1_200)
        card.connects = false
        engine.cancel()
        assertEquals(Response(1, Outcome.INTERRUPTED, null, 1_200_000), first.await())
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1041)), said())
        assertEquals(Response(2, Outcome.NO_CARD, null, 0), engine.command(command(select, id = 2)))
    }

    /**
     * A call queued behind a long one keeps its own deadline, counted from its
     * start: a presence check that waits 3 s for a command, then takes 4.5 s of its 5 s, isn't
     * stuck (§9.3).
     */
    @Test
    fun aCallQueuedBehindALongOneKeepsItsOwnDeadline() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.presenceMs = 4_500
        card.will(Will("answer", select, answer, us = 3_000_000, nfcTimeout = 5068))
        val long = async { engine.command(command(select)) }
        runCurrent()
        val queued = launch { engine.checkPresence() }
        advanceTimeBy(3_001)
        assertEquals(Outcome.OK, long.await().outcome)
        assertFalse(queued.isCompleted)
        advanceTimeBy(4_500)
        assertTrue(queued.isCompleted)
        assertEquals(emptyList<Message>(), said())
        assertTrue(engine.status.value.card is CardState.InPlace)
        assertFalse(engine.status.value.notAnswering)
    }

    /**
     * A card whose fields don't fit a `card` message (a type B card with 2 bytes of
     * application data) isn't announced, nor connected: the faceplate says why, until it leaves.
     */
    @Test
    fun aCardThatDoesntFitTheLinkIsShownNotAnnounced() = runTest {
        val unfit = FieldCard(Tech.B, "1A 2B 3C 4D", applicationData = "A1 23", protocolInfo = "00 81 71")
        val engine = engine(unfit)
        assertEquals(listOf<Message>(ReaderMessage(ReaderState.READY)), said())
        assertEquals(CardState.Unfit::class, engine.status.value.card::class)
        assertEquals("its application data has 2 bytes, not 4", (engine.status.value.card as CardState.Unfit).why)
        assertEquals(Response(1, Outcome.NO_CARD, null, 0), engine.command(command(select)))
        nfc.leaves()
        advanceTimeBy(1_001)
        assertEquals(CardState.None, engine.status.value.card)
        assertEquals(emptyList<Message>(), said())
        // The next card is announced under the first number: the one that didn't fit took none.
        nfc.arrives(FieldCard.typeA())
        runCurrent()
        settle()
        assertEquals(listOf<Message>(typeAIn(1041, Cause.ARRIVED)), said())
    }

    /** §9.4: close() ends the call; the card, connected again, comes back under a new number. */
    @Test
    fun cancelClosesTheConnectionAndTheCardIsActivatedAgain() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("hang", nfcTimeout = 30_068))
        val first = async { engine.command(command(select, timeout = 30_000)) }
        advanceTimeBy(1_200)
        engine.cancel()
        assertEquals(Response(1, Outcome.INTERRUPTED, null, 1_200_000), first.await())
        assertEquals(listOf<Message>(typeAIn(1042, Cause.RESET)), said())

        card.will(Will("answer_on_close", select, answer, nfcTimeout = 30_068))
        val second = async { engine.command(command(select, card = 1042, timeout = 30_000, id = 2)) }
        advanceTimeBy(1_150)
        engine.cancel()
        assertEquals(Response(2, Outcome.OK, b(answer), 1_150_000), second.await())
        assertEquals(listOf<Message>(typeAIn(1043, Cause.RESET)), said())
    }

    @Test
    fun aCancelBeforeTheNfcServiceDropsTheCommand() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        card.will(Will("vanish_on_reset"))
        // A reset holds the NFC service for up to 3 s; the command waits behind it.
        val reset = async { engine.reset(Reset(1, 1041)) }
        runCurrent()
        val waiting = async { engine.command(command(select, id = 2)) }
        runCurrent()
        engine.cancel()
        assertEquals(Response(1, Outcome.NO_CARD, null, 3_000_000), reset.await())
        assertEquals(Response(2, Outcome.CANCELLED, null, 0), waiting.await())
    }

    @Test
    fun resetActivatesTheCardAgainOrSaysItIsGone() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        assertEquals(Outcome.OK, engine.reset(Reset(1, 1041)).outcome)
        assertEquals(listOf<Message>(typeAIn(1042, Cause.RESET)), said())
        card.will(Will("vanish_on_reset"))
        assertEquals(Response(2, Outcome.NO_CARD, null, 3_000_000), engine.reset(Reset(2, 1042)))
        assertEquals(listOf<Message>(CardMessage(CardWord.OUT, 1042)), said())
    }

    /** §11.2: away, the card is out and the reader away; back, the card comes under a new number. */
    @Test
    fun theAppAwayAndNfcOffEndTheCard() = runTest {
        val engine = engine()
        said()
        engine.paused()
        runCurrent()
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), ReaderMessage(ReaderState.AWAY)), said())
        assertFalse(nfc.enabled)
        assertFalse(engine.foreground.value)
        // Away is no loss.
        assertEquals(ReaderStatus(power = NfcPower.ON, readerMode = false, limits = NfcLimits(65_279, true, 618)), engine.status.value)
        assertEquals(listOf(CardEvent.ARRIVED), events)
        engine.resumed()
        runCurrent()
        settle()
        assertEquals(listOf(ReaderMessage(ReaderState.READY), typeAIn(1042, Cause.ARRIVED)), said())

        nfc.power = NfcPower.OFF
        engine.powerChanged()
        assertEquals(listOf(CardMessage(CardWord.OUT, 1042), ReaderMessage(ReaderState.NFC_OFF)), said())
        assertEquals(NfcPower.OFF, engine.status.value.power)
        assertEquals(CardState.None, engine.status.value.card)
        nfc.power = NfcPower.ON
        engine.powerChanged()
        runCurrent()
        settle()
        assertEquals(listOf(ReaderMessage(ReaderState.READY), typeAIn(1043, Cause.ARRIVED)), said())
    }

    @Test
    fun goingAwayDuringACommandInterruptsIt() = runTest {
        val card = FieldCard.typeA()
        val engine = engine(card)
        said()
        card.will(Will("hang", nfcTimeout = 30_068))
        val running = async { engine.command(command(select, timeout = 30_000)) }
        advanceTimeBy(500)
        engine.paused()
        assertEquals(Outcome.INTERRUPTED, running.await().outcome)
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), ReaderMessage(ReaderState.AWAY)), said())
    }
}
