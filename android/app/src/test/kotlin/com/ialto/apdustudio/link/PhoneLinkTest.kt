// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.FakeNfc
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

/** The phone's end of pairing, linking and forgetting (phone-link.md §3.4, §4), on fakes. */
@OptIn(ExperimentalCoroutinesApi::class)
class PhoneLinkTest {
    private val pcFingerprint = PhoneLinkFiles.fingerprint("pc-cert.pem")
    private val otherPc = PhoneLinkFiles.fingerprint("other-pc-cert.pem")
    private val transport = FakeTransport(PhoneLinkFiles.fingerprint("phone-cert.pem"))
    private val store = MemoryPcStore()
    private val network = FakeLocalNetwork()
    private val limits = Limits(65_279, true)
    private val token = Bytes.parse("3C 7A 19 E2 05 8B 41 D6 0F 93 27 AE 5C 18 F4 6B")!!
    private val info = PcInfo(1, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20", "10.0.0.5"))
    private val pair = PairMessage(listOf(1), "0.1.0", "Pixel 6", limits, token)

    private val nfc = FakeNfc()

    /** The card side, the app on the screen. */
    private fun TestScope.reader() = CardEngine(backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 }, 1041).also {
        it.resumed()
        runCurrent()
    }

    private fun TestScope.phone(model: String = "Pixel 6", reader: CardEngine = reader()) = PhoneLink(
        backgroundScope, transport, store, PhoneSelf(model, "0.1.0", limits = { limits }), network, reader,
        { testScheduler.currentTime }, { WALL + testScheduler.currentTime },
    )

    private fun kept(addresses: List<String> = info.addresses) = KeptPc(pcFingerprint, "DESKTOP-1", 7816, addresses, WALL - 86_400_000, WALL - 3_600_000)

    /** Scans the code and lets the phone send its pair on [connection]. */
    private fun TestScope.paired(phone: PhoneLink, connection: FakeConnection = transport.connects()): FakeConnection {
        phone.scan(CODE)
        runCurrent()
        assertEquals(listOf<Message>(pair), connection.sent())
        return connection
    }

    @Test
    fun theComparisonValueComesBeforeAnyConnectionAndThePcIsKept() = runTest {
        val phone = phone()
        network.granted = false
        phone.scan(CODE)
        runCurrent()
        assertEquals(LinkPhase.Pairing("C145 444E A191 87A5", PairStep.LOCAL_NETWORK), phone.phase.value)
        assertEquals("C145 444E A191 87A5", phone.comparison)
        assertTrue(transport.calls.isEmpty())

        val connection = transport.connects()
        network.answer(true)
        runCurrent()
        // The token goes only to the PC that proves the code's key.
        assertEquals(listOf(FakeTransport.Call(info.addresses, 7816, pcFingerprint)), transport.calls)
        assertEquals(listOf<Message>(pair), connection.sent())
        assertEquals(LinkPhase.Pairing("C145 444E A191 87A5", PairStep.WAITING), phone.phase.value)

        advanceTimeBy(30_000)
        connection.pc(Paired(info))
        runCurrent()
        val pc = KeptPc(pcFingerprint, "DESKTOP-1", 7816, info.addresses, WALL + 30_000, WALL + 30_000)
        assertEquals(listOf(pc), store.all())
        assertEquals(listOf(pc), phone.pcs.value)
        assertEquals(LinkPhase.Linked(pc), phone.phase.value)
        assertNull(phone.told.value)
    }

    @Test
    fun theSamePairIsSentAgainWhenTheConnectionEnds() = runTest {
        val phone = phone()
        val first = paired(phone)
        first.fail(LinkFailure.Ended("the network"))
        runCurrent()
        assertEquals(LinkPhase.Pairing("C145 444E A191 87A5", PairStep.CONNECTING), phone.phase.value)
        val second = transport.connects(FakeConnection("10.0.0.5"))
        advanceTimeBy(999)
        assertEquals(1, transport.calls.size)
        advanceTimeBy(2)
        assertEquals(2, transport.calls.size)
        assertEquals(listOf<Message>(pair), second.sent())
        second.pc(Paired(info))
        runCurrent()
        // The address that answered is tried first next time.
        assertEquals(listOf("10.0.0.5", "192.168.1.20"), store.all().single().addresses)
    }

    @Test
    fun thePhoneWaits130SecondsFromItsFirstPair() = runTest {
        val phone = phone()
        val connection = paired(phone)
        advanceTimeBy(129_999)
        assertEquals(PairStep.WAITING, (phone.phase.value as LinkPhase.Pairing).step)
        advanceTimeBy(2)
        assertEquals(Told.UNFINISHED, phone.told.value)
        assertEquals(LinkPhase.Idle, phone.phase.value)
        assertTrue(connection.closed)
        assertTrue(store.all().isEmpty())
    }

    @Test
    fun aPcThatCanNoLongerBeReachedEndsThePairingAt130Seconds() = runTest {
        val phone = phone()
        paired(phone).fail(LinkFailure.Ended("the network"))
        runCurrent()
        // Tries at 1, 3, 7, 15, 31, 61, 91 and 121 s; the next would come after 130 s.
        advanceTimeBy(120_999)
        assertEquals(8, transport.calls.size)
        assertNull(phone.told.value)
        advanceTimeBy(2)
        assertEquals(9, transport.calls.size)
        assertEquals(Told.UNFINISHED, phone.told.value)
    }

    @Test
    fun eachRefusalOfThePcIsToldAndNothingIsKept() = runTest {
        val cases = mapOf(
            ErrorMessage(ErrorCode.NO_PAIRING, "x") to Told.Case.NO_PAIRING,
            ErrorMessage(ErrorCode.WRONG_CODE, "x") to Told.Case.WRONG_CODE,
            ErrorMessage(ErrorCode.PAIRING_STOPPED, "x") to Told.Case.PAIRING_STOPPED,
            ErrorMessage(ErrorCode.REFUSED, "x") to Told.Case.REFUSED,
            ErrorMessage(ErrorCode.NO_ANSWER, "x") to Told.Case.NO_ANSWER,
            ErrorMessage(ErrorCode.VERSION, "x", listOf(2)) to Told.Case.UPDATE_APP,
            ErrorMessage(ErrorCode.PROTOCOL, "x") to Told.Case.PROTOCOL,
        )
        val phone = phone()
        for ((error, case) in cases) {
            val connection = paired(phone)
            connection.pc(error)
            runCurrent()
            assertEquals(error.code.word, case, phone.told.value?.case)
            assertTrue(connection.closed)
            assertEquals(LinkPhase.Idle, phone.phase.value)
        }
        // §10.3: the phone's words, not the window's.
        assertEquals("Another device tried to pair at the same time: pairing stopped. Start again.", Told.PAIRING_STOPPED.text)
        assertEquals(
            "This phone’s app speaks version 1 of the link; ApduStudio needs 2: update ApduStudio for Android.",
            Told.update(Versions.choose(listOf(1), listOf(2)) as Versions.Choice.Update, listOf(1), listOf(2)).text,
        )
        assertTrue(store.all().isEmpty())
    }

    /** §4.2: Stop while ApduStudio's window asks about the phone: bye, so the PC withdraws its question. */
    @Test
    fun stopWhileThePcAsksSaysBye() = runTest {
        val phone = phone()
        val connection = paired(phone)
        phone.stop()
        runCurrent()
        assertEquals(listOf<Message>(Bye(ByeReason.STOPPED)), connection.sent())
        assertTrue(connection.closed)
        assertEquals(LinkPhase.Idle, phone.phase.value)
        assertNull(phone.told.value)
        assertTrue(store.all().isEmpty())
    }

    @Test
    fun aRefusalWhilePairingMeansNoPairingIsOpen() = runTest {
        store.keep(kept())
        val phone = phone()
        // At the first read, as TLS 1.3 brings it.
        paired(phone).fail(LinkFailure.Refused())
        runCurrent()
        assertEquals(Told.NO_PAIRING, phone.told.value)
        // A PC the phone kept no longer knows it (§3.4).
        assertTrue(store.all().isEmpty())
    }

    /**
     * A handshake that fails, whatever alert it brought, leaves the PC kept,
     * and is a failed try like any other: the phone says so, and tries again 1 s later (§3.4,
     * §11.3).
     */
    @Test
    fun aFailedHandshakeKeepsThePcAndTriesAgain() = runTest {
        store.keep(kept())
        val phone = phone()
        transport.fails(LinkFailure.Unreachable("The TLS handshake with 192.168.1.20 failed."))
        transport.fails(LinkFailure.Unreachable("No connection to 192.168.1.20, port 7816."))
        phone.link()
        runCurrent()
        assertEquals(Told.unreachable("DESKTOP-1"), phone.told.value)
        assertEquals(listOf(kept()), store.all())
        assertTrue(phone.phase.value is LinkPhase.Linking)
        advanceTimeBy(999)
        assertEquals(1, transport.calls.size)
        advanceTimeBy(2)
        assertEquals(2, transport.calls.size)
        // Then twice as long.
        advanceTimeBy(1_998)
        assertEquals(2, transport.calls.size)
        val connection = transport.connects()
        advanceTimeBy(2)
        assertEquals(3, transport.calls.size)
        assertTrue(connection.sent().single() is PhoneHello)
        phone.stop()
        runCurrent()
        assertEquals(null, phone.told.value)
        assertEquals(LinkPhase.Idle, phone.phase.value)
    }

    @Test
    fun aPcWithAnotherKeyIsSentNothing() = runTest {
        val phone = phone()
        transport.fails(LinkFailure.OtherKey("192.168.1.20"))
        phone.scan(CODE.replace(PC_HEX, "0C7B2B4802FF1FF4966D1BAB6077967695D898027B78317B465FC6AA46987CFD"))
        runCurrent()
        assertEquals("DEFE D023 5655 C98C", phone.comparison)
        assertEquals(otherPc, transport.calls.single().pin)
        assertEquals(Told.Case.OTHER_KEY, phone.told.value?.case)
        assertTrue(store.all().isEmpty())
    }

    @Test
    fun withoutTheLocalNetworkThePhoneConnectsToNothing() = runTest {
        val phone = phone()
        network.granted = false
        phone.scan(CODE)
        runCurrent()
        network.answer(false)
        runCurrent()
        assertEquals(Told.LOCAL_NETWORK, phone.told.value)
        assertTrue(transport.calls.isEmpty())

        // Linking says the same, without asking again.
        store.keep(kept())
        phone.link()
        runCurrent()
        assertEquals(Told.LOCAL_NETWORK, phone.told.value)
        assertEquals(1, network.asked)
        assertTrue(transport.calls.isEmpty())
    }

    @Test
    fun codesThatArentReadAreToldAndNothingStarts() = runTest {
        val phone = phone()
        for ((text, told) in listOf("https://example.com" to Told.NOT_A_CODE, CODE.replace("PAIR:1:", "PAIR:2:") to Told.NEWER, CODE.replace("10.0.0.5", "8.8.8.8") to Told.NOT_LOCAL)) {
            phone.scan(text)
            runCurrent()
            assertEquals(told, phone.told.value)
        }
        assertNull(phone.comparison)
        assertTrue(transport.calls.isEmpty())
    }

    @Test
    fun aMessageOtherThanPairedOrErrorIsAProtocolError() = runTest {
        val phone = phone()
        val connection = paired(phone)
        connection.pc(Ping)
        runCurrent()
        assertEquals(ErrorCode.PROTOCOL, (connection.sent().single() as ErrorMessage).code)
        assertTrue(connection.closed)
        assertEquals(Told.Case.PROTOCOL, phone.told.value?.case)

        // A version the phone didn't list, too (§7).
        val second = paired(phone)
        second.pc(Paired(info.copy(version = 2)))
        runCurrent()
        assertEquals(ErrorCode.PROTOCOL, (second.sent().single() as ErrorMessage).code)
        assertTrue(store.all().isEmpty())
    }

    @Test
    fun linkingSaysHelloAndKeepsWhatThePcSays() = runTest {
        store.keep(kept(listOf("10.0.0.5", "192.168.1.20")))
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        assertEquals(FakeTransport.Call(listOf("10.0.0.5", "192.168.1.20"), 7816, pcFingerprint), transport.calls.single())
        assertEquals(listOf<Message>(PhoneHello(listOf(1), "0.1.0", "Pixel 6", limits)), connection.sent())
        connection.pc(PcHello(info.copy(pc = "LAB-PC", addresses = listOf("192.168.1.20", "8.8.8.8", "172.16.0.9"))))
        runCurrent()
        val pc = store.all().single()
        assertEquals("LAB-PC", pc.name)
        // Its addresses on the local network, the one that answered first.
        assertEquals(listOf("192.168.1.20", "172.16.0.9"), pc.addresses)
        assertEquals(WALL, pc.linkedMs)
        assertEquals(LinkPhase.Linked(pc), phone.phase.value)
        // The link starts with the reader, and the card if one is in (§5.3).
        assertEquals(listOf<Message>(ReaderMessage(ReaderState.READY)), connection.sent())

        connection.pc(Ping)
        runCurrent()
        assertEquals(listOf<Message>(Pong), connection.sent())
    }

    @Test
    fun aPcThatNoLongerKnowsThePhoneIsForgotten() = runTest {
        val phone = phone()
        // At the first read (TLS 1.3), or as not_paired while a pairing is open there.
        val refusals = listOf(
            { transport.connects().fail(LinkFailure.Refused()) },
            { transport.connects().pc(ErrorMessage(ErrorCode.NOT_PAIRED, "x")) },
        )
        for (refuse in refusals) {
            store.keep(kept())
            refuse()
            phone.link()
            runCurrent()
            assertEquals(Told.noLongerKnows("DESKTOP-1"), phone.told.value)
            assertEquals("DESKTOP-1 no longer knows this phone: pair again.", phone.told.value?.text)
            assertTrue(store.all().isEmpty())
            assertTrue(phone.pcs.value.isEmpty())
        }
    }

    @Test
    fun aPcWithAnotherKeyIsKeptAndToldOf() = runTest {
        store.keep(kept())
        val phone = phone()
        transport.fails(LinkFailure.OtherKey("192.168.1.20"))
        phone.link()
        runCurrent()
        assertEquals(
            "DESKTOP-1 doesn’t prove it is the PC this phone paired with. If “New identity...” was chosen in its Phones dialog, or ApduStudio reinstalled, pair again.",
            phone.told.value?.text,
        )
        assertEquals(1, store.all().size)
    }

    @Test
    fun forgettingTheLinkedPcSaysByeAndCloses() = runTest {
        store.keep(kept())
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        connection.pc(PcHello(info))
        runCurrent()
        connection.sent()
        phone.forget(pcFingerprint)
        runCurrent()
        assertEquals(listOf<Message>(Bye(ByeReason.FORGOTTEN)), connection.sent())
        assertTrue(connection.closed)
        assertTrue(store.all().isEmpty())
        assertEquals(LinkPhase.Idle, phone.phase.value)
        assertNull(phone.told.value)
    }

    /** §5.3: Forget as the PC's hello comes, before the phone's reader: bye forgotten, and nothing else. */
    @Test
    fun forgettingAsTheLinkStartsSaysByeBeforeReader() = runTest {
        store.keep(kept())
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        connection.sent()
        connection.pc(PcHello(info))
        phone.forget(pcFingerprint)
        runCurrent()
        assertEquals(listOf<Message>(Bye(ByeReason.FORGOTTEN)), connection.sent())
        assertTrue(connection.closed)
        assertTrue(store.all().isEmpty())
        assertEquals(LinkPhase.Idle, phone.phase.value)
        assertNull(phone.told.value)
    }

    @Test
    fun aPcThatForgetsThePhoneIsForgottenToo() = runTest {
        store.keep(kept())
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        connection.pc(PcHello(info))
        runCurrent()
        connection.pc(Bye(ByeReason.FORGOTTEN))
        runCurrent()
        assertEquals("DESKTOP-1 forgot this phone: pair again to use it.", phone.told.value?.text)
        assertTrue(store.all().isEmpty())
        assertTrue(connection.closed)
    }

    @Test
    fun stopEndsTheLinkWithByeAndTellsNothing() = runTest {
        store.keep(kept())
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        connection.pc(PcHello(info))
        runCurrent()
        connection.sent()
        phone.stop()
        runCurrent()
        assertEquals(listOf<Message>(Bye(ByeReason.STOPPED)), connection.sent())
        assertTrue(connection.closed)
        assertEquals(LinkPhase.Idle, phone.phase.value)
        assertNull(phone.told.value)
        assertEquals(1, store.all().size)
    }

    @Test
    fun aKeystoreThatFailsIsToldAndNothingConnects() = runTest {
        transport.noKey = true
        val phone = phone()
        phone.scan(CODE)
        runCurrent()
        assertEquals(Told.NO_KEY, phone.told.value)
        assertEquals(LinkPhase.Idle, phone.phase.value)
        store.keep(kept())
        phone.link()
        runCurrent()
        assertEquals(Told.NO_KEY, phone.told.value)
        assertTrue(transport.calls.isEmpty())
    }

    /** What nothing foresaw stops the link, with words, rather than ending the app. */
    @Test
    fun aFaultStopsTheLinkAndSaysSo() = runTest {
        store.keep(kept())
        val phone = phone()
        val connection = transport.connects()
        phone.link()
        runCurrent()
        connection.pc(PcHello(info))
        runCurrent()
        connection.sent()
        phone.failed(IllegalStateException("x"))
        runCurrent()
        assertEquals(listOf<Message>(Bye(ByeReason.STOPPED)), connection.sent())
        assertEquals(Told.Case.FAULT, phone.told.value?.case)
        assertEquals(LinkPhase.Idle, phone.phase.value)
    }

    @Test
    fun aPcNameShowsOneMarkOnEachCharacterAtMost() {
        val stacked = kept().copy(name = "DESKTOP-1" + "\u0301".repeat(40))
        assertEquals("DESKTOP-1\u0301", stacked.shown)
        // A decomposed é keeps its accent; marks with no character under them go, and leave no space.
        assertEquals("Cafe\u0301 LAB", kept().copy(name = "\u0301\u0302Cafe\u0301\u0302 \u0303 LAB \u20DD").shown)
        assertEquals("The PC", kept().copy(name = "\u0301\u0301").shown)
        // A mark dropped leaves no space at the start.
        assertEquals("LAB-PC", kept().copy(name = "\u0301 LAB-PC").shown)
    }

    @Test
    fun theDeviceIsTheModelCutAt40CodePoints() {
        assertEquals("📱".repeat(40), PhoneSelf("📱".repeat(45), "0.1.0").device)
        assertEquals("Android", PhoneSelf("", "0.1.0").device)
        assertEquals("Pixel 6", PhoneSelf("Pixel 6", "0.1.0").device)
    }

    private companion object {
        const val WALL = 1_797_000_000_000L
        const val PC_HEX = "90D4B36DAAF379104E31811387A31D458992A63772E962F9509580E7635018CC"
        const val CODE = "APDUSTUDIO-PAIR:1:7816:3C7A19E2058B41D60F9327AE5C18F46B:$PC_HEX:192.168.1.20+10.0.0.5"
    }
}
