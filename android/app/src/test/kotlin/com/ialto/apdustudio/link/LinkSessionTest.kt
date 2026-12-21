// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import com.ialto.apdustudio.model.ExchangeKey
import com.ialto.apdustudio.model.Traffic
import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.FakeNfc
import com.ialto.apdustudio.nfc.FieldCard
import com.ialto.apdustudio.nfc.Will
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The link itself (phone-link.md §5.3, §9, §11), from the PC's `hello` on, on fakes. */
@OptIn(ExperimentalCoroutinesApi::class)
class LinkSessionTest {
    private val transport = FakeTransport(PhoneLinkFiles.fingerprint("phone-cert.pem"))
    private val store = MemoryPcStore()
    private val nfc = FakeNfc()
    private val card = FieldCard.typeA()
    private val info = PcInfo(1, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20"))
    private val pc = KeptPc(PhoneLinkFiles.fingerprint("pc-cert.pem"), "DESKTOP-1", 7816, listOf("192.168.1.20"), WALL, null)

    private val select = "00 A4 04 00 06 F0 41 50 44 55 01 00"
    private val answer = "6F 08 84 06 F0 41 50 44 55 01 90 00"

    private lateinit var reader: CardEngine
    private val network = FakeLocalNetwork()

    /** A phone with the card on it, linked: what it sent after `hello` is read already. */
    private fun TestScope.linked(): Pair<PhoneLink, FakeConnection> {
        nfc.arrives(card)
        reader = CardEngine(backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 }, 1041)
        reader.resumed()
        // The card laid settles before the link (§8.2).
        runCurrent()
        advanceTimeBy(CardEngine.SETTLE_MS)
        runCurrent()
        store.keep(pc)
        val phone = PhoneLink(
            backgroundScope, transport, store, PhoneSelf("Pixel 6", "0.1.0"), network, reader,
            { testScheduler.currentTime }, { WALL + testScheduler.currentTime },
        )
        val connection = hello(phone)
        assertEquals(listOf(ReaderMessage(ReaderState.READY), cardIn(1041, Cause.ARRIVED)), connection.sent())
        return phone to connection
    }

    /** The next connection: the phone says `hello`, the PC answers. */
    private fun TestScope.hello(phone: PhoneLink? = null): FakeConnection {
        val connection = transport.connects()
        phone?.link()
        runCurrent()
        assertTrue(connection.sent().single() is PhoneHello)
        connection.pc(PcHello(info))
        runCurrent()
        return connection
    }

    private fun cardIn(number: Long, cause: Cause) = CardMessage(
        CardWord.IN, number, cause, Tech.A, b("08 A1 23 45"), atr = b("3B 84 80 01 41 50 44 55 05"), historical = b("41 50 44 55"),
        atqa = b("04 00"), sak = b("20"), limits = Limits(65_279, true),
    )

    private fun b(hex: String) = Bytes.parse(hex)!!

    private fun command(id: Long, apdu: String = select, card: Long = 1041, timeout: Int = 5000) =
        Command(id, card, b(apdu), timeout, Show("SELECT", true, From.PERSON, false, id))

    @Test
    fun commandsAndTheirResponses() = runTest {
        val (_, connection) = linked()
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        connection.pc(command(1))
        advanceTimeBy(20)
        assertEquals(listOf<Message>(Response(1, Outcome.OK, b(answer), 18_000)), connection.sent())
        connection.pc(Meaning(1, "Success"))
        // A meaning for no command the phone knows is ignored (§9.1).
        connection.pc(Meaning(9, "Success"))
        connection.pc(command(2, "FF CA 00 00 00"))
        runCurrent()
        assertEquals(listOf<Message>(Response(2, Outcome.OK, b("08 A1 23 45 90 00"), 0)), connection.sent())
        assertFalse(connection.closed)
    }

    /** §9.5: for the faceplate, each command, its response, ApduStudio's meaning and the round trip. */
    @Test
    fun theLinksCommandsAreKeptForTheFaceplate() = runTest {
        val (phone, connection) = linked()
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        val start = testScheduler.currentTime
        connection.pc(command(1))
        runCurrent()
        // The link began as the test's command did, once the card settled.
        assertEquals(LinkLog(listOf(LinkExchange(command(1), start, link = 1)), link = 1, sinceMs = start), phone.log.value)
        advanceTimeBy(20)
        connection.sent()
        advanceTimeBy(9)
        connection.pc(Meaning(1, "Success"))
        // Only an ok response has words for its status word.
        connection.pc(Meaning(2, "Success"))
        runCurrent()
        assertEquals(
            LinkLog(
                listOf(LinkExchange(command(1), start, Response(1, Outcome.OK, b(answer), 18_000), start + 18, "Success", link = 1)),
                rttMs = 11, link = 1, sinceMs = start,
            ),
            phone.log.value,
        )
    }

    /**
     * §11.2: an automatic link to the same PC keeps the exchanges, in memory. The new link's
     * requests start again at 1 (§9.1): its number tells them apart, for the PC's words and for
     * the faceplate.
     */
    @Test
    fun anAutomaticLinkKeepsTheExchanges() = runTest {
        val (phone, connection) = linked()
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        connection.pc(command(1))
        advanceTimeBy(20)
        connection.pc(Meaning(1, "Success"))
        runCurrent()
        val again = transport.connects()
        connection.fail(LinkFailure.Ended("dropped"))
        advanceTimeBy(1_001)
        again.pc(PcHello(info))
        runCurrent()
        assertTrue(phone.phase.value is LinkPhase.Linked)
        assertEquals(1, phone.log.value.exchanges.size)
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        again.pc(command(1))
        advanceTimeBy(20)
        again.pc(Meaning(1, "Again"))
        runCurrent()
        val log = phone.log.value
        assertEquals(listOf(Triple(1, 1L, "Success"), Triple(2, 1L, "Again")), log.exchanges.map { Triple(it.link, it.command.id, it.meaning) })
        assertEquals(listOf(ExchangeKey(1, 1), ExchangeKey(2, 1)), Traffic.of(log).exchanges.map { it.key })
    }

    /** A command the link left without its answer goes with it: its result is dropped (§11.2), the person told (§10.3). */
    @Test
    fun aCommandLeftWithoutItsAnswerGoesWithItsLink() = runTest {
        val (phone, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        runCurrent()
        assertEquals(1, phone.log.value.exchanges.size)
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        assertTrue(phone.log.value.exchanges.isEmpty())
        assertEquals(Told.UNANSWERED, phone.told.value)
        phone.stop()
        runCurrent()
    }

    /** Linked, with one exchange in the log. */
    private fun TestScope.withAnExchange(): Pair<PhoneLink, FakeConnection> {
        val (phone, connection) = linked()
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        connection.pc(command(1))
        advanceTimeBy(20)
        runCurrent()
        assertEquals(1, phone.log.value.exchanges.size)
        return phone to connection
    }

    /** No link follows: the exchanges go (§11.2), whatever ended it for good. */
    private fun PhoneLink.endedForGood(told: Told.Case) {
        assertEquals(LinkPhase.Idle, phase.value)
        assertEquals(told, this.told.value?.case)
        assertTrue(log.value.exchanges.isEmpty())
    }

    @Test
    fun thePcForgettingThePhoneClearsTheExchanges() = runTest {
        val (phone, connection) = withAnExchange()
        connection.pc(Bye(ByeReason.FORGOTTEN))
        runCurrent()
        phone.endedForGood(Told.Case.FORGOTTEN)
    }

    @Test
    fun thePcNoLongerKnowingThePhoneClearsTheExchanges() = runTest {
        val (phone, connection) = withAnExchange()
        connection.pc(ErrorMessage(ErrorCode.NOT_PAIRED, "x"))
        runCurrent()
        phone.endedForGood(Told.Case.FORGOTTEN)
    }

    @Test
    fun noVersionInCommonClearsTheExchanges() = runTest {
        val (phone, connection) = withAnExchange()
        connection.pc(ErrorMessage(ErrorCode.VERSION, "x", listOf(2)))
        runCurrent()
        phone.endedForGood(Told.Case.UPDATE_APP)
    }

    @Test
    fun thePcRefusingTheNextLinkClearsTheExchanges() = runTest {
        val (phone, connection) = withAnExchange()
        val refused = transport.connects()
        connection.fail(LinkFailure.Ended("dropped"))
        advanceTimeBy(1_001)
        refused.fail(LinkFailure.Refused())
        runCurrent()
        phone.endedForGood(Told.Case.FORGOTTEN)
    }

    @Test
    fun theLocalNetworkRefusedClearsTheExchanges() = runTest {
        val (phone, connection) = withAnExchange()
        network.granted = false
        connection.fail(LinkFailure.Ended("dropped"))
        advanceTimeBy(1_001)
        phone.endedForGood(Told.Case.LOCAL_NETWORK)
    }

    /** §11.2: the exchanges go on Stop, and on a link the person asks for, to this PC or another. */
    @Test
    fun stopOrALinkAskedForClearsTheExchanges() = runTest {
        val (phone, connection) = linked()
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        connection.pc(command(1))
        advanceTimeBy(20)
        runCurrent()
        assertEquals(1, phone.log.value.exchanges.size)
        phone.stop()
        runCurrent()
        assertTrue(phone.log.value.exchanges.isEmpty())

        val again = hello(phone)
        card.will(Will("answer", select, answer, us = 18_042, nfcTimeout = 5068))
        again.pc(command(1))
        advanceTimeBy(20)
        runCurrent()
        assertEquals(1, phone.log.value.exchanges.size)
        val third = transport.connects()
        phone.link()
        runCurrent()
        third.pc(PcHello(info))
        runCurrent()
        assertTrue(phone.phase.value is LinkPhase.Linked)
        assertTrue(phone.log.value.exchanges.isEmpty())
    }

    /** §5.3: card first, then response. */
    @Test
    fun theCardsNewsComeBeforeTheResponse() = runTest {
        val (_, connection) = linked()
        card.will(Will("lose", us = 300_125))
        connection.pc(command(1))
        advanceTimeBy(301)
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), Response(1, Outcome.LOST, null, 300_000)), connection.sent())
    }

    @Test
    fun pingIsAnsweredAtOnceEvenDuringACommand() = runTest {
        val (_, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        advanceTimeBy(5_000)
        connection.pc(Ping)
        runCurrent()
        assertEquals(listOf<Message>(Pong), connection.sent())
    }

    /** §5.3: the phone queues no request, and sends nothing of the second to the card. */
    @Test
    fun aRequestWhileAnotherAwaitsItsResponseEndsTheLink() = runTest {
        val (phone, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        runCurrent()
        connection.pc(command(2, "00 20 00 01 04 31 32 33 34"))
        runCurrent()
        assertEquals(listOf<Message>(ErrorMessage(ErrorCode.PROTOCOL, "command 2 came while command 1 is in flight.")), connection.sent())
        assertTrue(connection.closed)
        assertEquals(listOf(select to 30_068), card.sent)
        // §10.3, told while the phone links again: a notice, not an alarm.
        assertEquals(Told.CROSSED, phone.told.value)
        assertTrue(phone.phase.value is LinkPhase.Linking)
    }

    @Test
    fun cancelInterruptsTheCommandAndTheCardComesBackReset() = runTest {
        val (_, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        advanceTimeBy(1_200)
        // A cancel for another id awaits nothing: ignored (§9.4).
        connection.pc(Cancel(7))
        runCurrent()
        assertTrue(connection.sent().isEmpty())
        connection.pc(Cancel(1))
        runCurrent()
        assertEquals(listOf(cardIn(1042, Cause.RESET), Response(1, Outcome.INTERRUPTED, null, 1_200_000)), connection.sent())
    }

    @Test
    fun resetGivesTheCardANewNumber() = runTest {
        val (_, connection) = linked()
        connection.pc(Reset(1, 1041))
        runCurrent()
        assertEquals(listOf(cardIn(1042, Cause.RESET), Response(1, Outcome.OK, null, 0)), connection.sent())
    }

    /** §11.2: Stop answers `interrupted` without waiting for the card, then `bye` `stopped`; no link again. */
    @Test
    fun stopDuringACommandAnswersInterruptedThenBye() = runTest {
        val (phone, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        advanceTimeBy(950)
        phone.stop()
        runCurrent()
        assertEquals(listOf(Response(1, Outcome.INTERRUPTED, null, 950_000), Bye(ByeReason.STOPPED)), connection.sent())
        assertTrue(connection.closed)
        assertEquals(LinkPhase.Idle, phone.phase.value)
        advanceTimeBy(60_000)
        assertEquals(1, transport.calls.size)
    }

    /** §11.1, §11.3: 12 s with nothing from the PC, `bye` `silent`; the phone links again 1 s later. */
    @Test
    fun aSilentPcIsLeftAndLinkedAgain() = runTest {
        val (phone, connection) = linked()
        advanceTimeBy(11_999)
        assertFalse(connection.closed)
        advanceTimeBy(2)
        assertEquals(listOf<Message>(Bye(ByeReason.SILENT)), connection.sent())
        assertTrue(connection.closed)
        assertEquals(LinkPhase.Linking(store.all().single()), phone.phase.value)
        advanceTimeBy(998)
        val again = transport.connects()
        advanceTimeBy(2)
        assertEquals(2, transport.calls.size)
        assertTrue(again.sent().single() is PhoneHello)
    }

    /** §11.2: a command in flight goes to its end; its result is dropped, and the next link waits for it. */
    @Test
    fun aLinkThatDropsDuringACommandLinksAgainOnceTheCommandEnded() = runTest {
        val (phone, connection) = linked()
        card.will(Will("slow", "00 D6 00 00 01 2A", "90 00", us = 3_000_000, nfcTimeout = 5002))
        connection.pc(command(1, "00 D6 00 00 01 2A"))
        runCurrent()
        connection.fail(LinkFailure.Ended("dropped"))
        val again = transport.connects()
        runCurrent()
        // §10.3: whether the card received it isn't known, and the person is told so while linking again.
        assertEquals(Told.UNANSWERED, phone.told.value)
        assertTrue(phone.phase.value is LinkPhase.Linking)
        advanceTimeBy(2_999)
        assertEquals(1, transport.calls.size)
        advanceTimeBy(2)
        assertEquals(2, transport.calls.size)
        assertTrue(again.sent().single() is PhoneHello)
        again.pc(PcHello(info))
        runCurrent()
        // The card stayed connected: the same number, announced again (§8.2); nothing of command 1.
        assertEquals(listOf(ReaderMessage(ReaderState.READY), cardIn(1041, Cause.ARRIVED)), again.sent())
    }

    /**
     * §11.3: 5 s after `bye` `closing`, then twice as long after each failed try. The phone says
     * the PC closed, and keeps saying it while the PC can't be reached: no network fault.
     */
    @Test
    fun afterByeClosingThePhoneWaitsFiveSecondsThenTwiceAsLong() = runTest {
        val (phone, connection) = linked()
        connection.pc(Bye(ByeReason.CLOSING))
        runCurrent()
        assertTrue(connection.closed)
        assertEquals(Told.Case.CLOSED, phone.told.value?.case)
        transport.fails(LinkFailure.Unreachable("off"))
        advanceTimeBy(4_999)
        assertEquals(1, transport.calls.size)
        advanceTimeBy(2)
        assertEquals(2, transport.calls.size)
        assertEquals(Told.Case.CLOSED, phone.told.value?.case)
        transport.connects()
        advanceTimeBy(9_998)
        assertEquals(2, transport.calls.size)
        advanceTimeBy(2)
        assertEquals(3, transport.calls.size)
    }

    /** §11.3: the phone links again by itself only while the app is on the screen. */
    @Test
    fun awayThePhoneWaitsToBeBackToLinkAgain() = runTest {
        val (phone, connection) = linked()
        reader.paused()
        runCurrent()
        assertEquals(listOf(CardMessage(CardWord.OUT, 1041), ReaderMessage(ReaderState.AWAY)), connection.sent())
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        // Android cuts the network of an app out of view: the person is told so on coming back.
        assertEquals(Told.Case.AWAY, phone.told.value?.case)
        advanceTimeBy(10_000)
        assertEquals(1, transport.calls.size)
        val again = transport.connects()
        reader.resumed()
        runCurrent()
        assertEquals(2, transport.calls.size)
        again.pc(PcHello(info))
        runCurrent()
        // Linked again: said once, for a while, then gone (§11.2).
        assertTrue(phone.phase.value is LinkPhase.Linked)
        assertEquals(Told.Case.AWAY, phone.told.value?.case)
        advanceTimeBy(7_999)
        assertEquals(Told.Case.AWAY, phone.told.value?.case)
        advanceTimeBy(2)
        assertNull(phone.told.value)
    }

    /** Linked again, the first command takes LINKED AGAIN's place at once, rather than come back under it. */
    @Test
    fun aCommandEndsLinkedAgainAtOnce() = runTest {
        val (phone, connection) = linked()
        reader.paused()
        runCurrent()
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        val again = transport.connects()
        reader.resumed()
        runCurrent()
        again.pc(PcHello(info))
        runCurrent()
        assertEquals(Told.Case.AWAY, phone.told.value?.case)
        advanceTimeBy(2_000)
        again.pc(command(7, "FF CA 00 00 00"))
        runCurrent()
        assertNull(phone.told.value)
    }

    /** AWAY's cause is only likely: back on the screen, a PC that can't be reached says so in its place. */
    @Test
    fun aPcNotReachedOnComingBackReplacesAway() = runTest {
        val (phone, connection) = linked()
        reader.paused()
        runCurrent()
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        assertEquals(Told.Case.AWAY, phone.told.value?.case)
        transport.fails(LinkFailure.Unreachable("off"))
        reader.resumed()
        advanceTimeBy(1_001)
        assertEquals(2, transport.calls.size)
        assertEquals(Told.Case.UNREACHABLE, phone.told.value?.case)
    }

    /** §11.3: no link again after the PC forgot the phone. */
    @Test
    fun aPcThatForgetsThePhoneIsNotLinkedAgain() = runTest {
        val (phone, connection) = linked()
        connection.pc(Bye(ByeReason.FORGOTTEN))
        advanceTimeBy(60_000)
        assertEquals(1, transport.calls.size)
        assertEquals(Told.Case.FORGOTTEN, phone.told.value?.case)
    }

    @Test
    fun aMessageThatHasNoPlaceOnALinkIsAProtocolError() = runTest {
        val (phone, connection) = linked()
        connection.pc(Paired(info))
        runCurrent()
        assertEquals(listOf<Message>(ErrorMessage(ErrorCode.PROTOCOL, "A message of type paired on a link.")), connection.sent())
        assertTrue(connection.closed)
        assertEquals(Told.protocol("DESKTOP-1"), phone.told.value)
    }

    /** A plain drop, with nothing in flight, shows LINKING alone (§10.3). */
    @Test
    fun aPlainDropTellsNothing() = runTest {
        val (phone, connection) = linked()
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        assertEquals(null, phone.told.value)
        assertTrue(phone.phase.value is LinkPhase.Linking)
    }

    /** LINK, as the automatic relink, waits for a command a dropped link left; Stop ends that command. */
    @Test
    fun stopEndsACommandALinkLeftAndLinkWaitsForIt() = runTest {
        val (phone, connection) = linked()
        card.will(Will("hang", nfcTimeout = 30_068))
        connection.pc(command(1, timeout = 30_000))
        runCurrent()
        connection.fail(LinkFailure.Ended("dropped"))
        runCurrent()
        phone.stop()
        runCurrent()
        // close() ended the transceive: the card, connected again, has a new number (§9.4).
        assertEquals(1, card.sent.size)
        val again = transport.connects()
        phone.link()
        runCurrent()
        assertTrue(again.sent().single() is PhoneHello)
        again.pc(PcHello(info))
        runCurrent()
        assertEquals(listOf(ReaderMessage(ReaderState.READY), cardIn(1042, Cause.ARRIVED)), again.sent())
    }

    private companion object {
        const val WALL = 1_797_000_000_000L
    }
}
