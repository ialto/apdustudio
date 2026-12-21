// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals

/**
 * Android's reader mode, with the fake card of the transcripts (tests/phone-link/README.md): a
 * card comes and goes, and does at each `transceive` what its next [Will] says, on the test's
 * clock. A `transceive` that no [Will] announced fails the test.
 */
class FakeNfc : NfcReaderPort {
    override var power = NfcPower.ON

    var enabled = false
        private set

    /** How many times reader mode went on. */
    var enables = 0
        private set
    private var onCard: ((FoundCard) -> Unit)? = null

    /** The card in the field. */
    var card: FieldCard? = null
        private set

    /** The test's clock, in ms. */
    var clock: () -> Long = { 0 }

    /**
     * When the `transceive` in progress ends by itself, if the card's own time moves the clock
     * (`answer`, `lose`, `fail`, `stale`): the transcripts' harness moves it so far. A `slow`
     * card, a hang, a freeze wait for the transcript's `wait`.
     */
    var dueAt: Long? = null

    override suspend fun enable(onCard: (FoundCard) -> Unit) {
        enabled = true
        enables++
        this.onCard = onCard
        val card = card ?: return
        if (card.vanishOnReset) {
            leaves()
        } else {
            found(card)
        }
    }

    override suspend fun disable() {
        enabled = false
        onCard = null
    }

    /** [card] comes into the field. */
    fun arrives(card: FieldCard) {
        this.card = card
        if (enabled) found(card)
    }

    fun leaves() {
        card = null
    }

    /** Reader mode reports [card], under a new tag. */
    fun found(card: FieldCard) {
        onCard?.invoke(card.tag(this))
    }

    /** Reader mode reports a card of the test's own making. */
    fun report(card: FoundCard) {
        onCard?.invoke(card)
    }
}

/** What the fake card does at the next `transceive`, as `phone.card.will` says it. */
class Will(
    val does: String,
    val apdu: String? = null,
    val answer: String? = null,
    val us: Long = 0,
    val nfcTimeout: Int? = null,
)

/** A card of the transcripts' `setup`: its fields, and what it will do. */
class FieldCard(
    val tech: Tech,
    val uid: String,
    val atqa: String? = null,
    val sak: String? = null,
    val applicationData: String? = null,
    val protocolInfo: String? = null,
    val pmm: String? = null,
    val systemCode: String? = null,
    val dsfid: String? = null,
    val responseFlags: String? = null,
    val historical: String? = null,
    val hiLayerResponse: String? = null,
    val storage: Set<StorageClass> = emptySet(),
    val isoDep: Boolean = true,
    val maxCommand: Int = 65_279,
    val extended: Boolean = true,
    /** Whether `IsoDep.connect()` succeeds while the card is there. */
    var connects: Boolean = true,
) {
    val wills = ArrayDeque<Will>()

    /** The next time reader mode goes off and on, the card isn't found again. */
    var vanishOnReset = false

    /** How long the NFC service takes to say whether the card is there. */
    var presenceMs = 0L

    /** How often the phone asked whether the card is there. */
    var presenceChecks = 0

    /** Asking whether the card is there fails. */
    var presenceFails = false

    /** The commands that reached the card, and their NFC timeouts. */
    val sent = mutableListOf<Pair<String, Int>>()

    fun will(will: Will) {
        if (will.does == "vanish_on_reset") vanishOnReset = true else wills.addLast(will)
    }

    fun tag(nfc: FakeNfc): FoundCard {
        val tag = FakeTag(nfc, this)
        fun bytes(text: String?) = text?.let(Hex::parse)
        val facts = CardFacts(
            tech, Hex.parse(uid), bytes(atqa), bytes(sak), bytes(applicationData), bytes(protocolInfo), bytes(pmm), bytes(systemCode),
            bytes(dsfid), bytes(responseFlags), bytes(historical), bytes(hiLayerResponse), storage,
        )
        return FoundCard(facts, tag, tag.takeIf { isoDep })
    }

    companion object {
        /** The type A card of the transcripts. */
        fun typeA() = FieldCard(Tech.A, "08 A1 23 45", atqa = "04 00", sak = "20", historical = "41 50 44 55")
    }
}

/** A tag object of the NFC service, for one discovery of [card]. */
private class FakeTag(private val nfc: FakeNfc, private val card: FieldCard) : TagPort, IsoDepPort {
    private var connected = false
    private var closing: CompletableDeferred<Unit>? = null

    override suspend fun isPresent(): Boolean {
        card.presenceChecks++
        delay(card.presenceMs)
        if (card.presenceFails) throw NfcException(NfcFailure.IO)
        return nfc.card === card
    }

    override val maxTransceiveLength get() = card.maxCommand
    override val extended get() = card.extended
    override val defaultTimeoutMs get() = 618

    override suspend fun connect() {
        if (nfc.card !== card) throw NfcException(NfcFailure.TAG_LOST)
        if (!card.connects) throw NfcException(NfcFailure.IO)
        connected = true
    }

    override suspend fun transceive(apdu: ByteArray, nfcTimeoutMs: Int): ByteArray {
        if (!connected) throw NfcException(NfcFailure.NOT_CONNECTED)
        val sent = Hex.format(apdu)
        val will = card.wills.removeFirstOrNull() ?: throw AssertionError("A transceive no phone.card.will announced: $sent")
        card.sent += sent to nfcTimeoutMs
        will.apdu?.let { assertEquals("the command sent", it, sent) }
        will.nfcTimeout?.let { assertEquals("the NFC timeout of $sent", it, nfcTimeoutMs) }
        val closed = CompletableDeferred<Unit>().also { closing = it }
        try {
            if (will.does in TIMED) nfc.dueAt = nfc.clock() + will.us / 1000
            return when (will.does) {
                "answer", "slow" -> {
                    delay(will.us / 1000)
                    Hex.parse(will.answer!!)
                }
                "lose" -> {
                    delay(will.us / 1000)
                    nfc.leaves()
                    throw NfcException(NfcFailure.TAG_LOST)
                }
                "fail" -> {
                    delay(will.us / 1000)
                    throw NfcException(NfcFailure.IO)
                }
                "stale" -> {
                    delay(will.us / 1000)
                    // The card left and came back: the NFC service reports it as a new tag.
                    nfc.found(card)
                    throw NfcException(NfcFailure.STALE)
                }
                "hang" -> {
                    if (withTimeoutOrNull(nfcTimeoutMs + 2L) { closed.await() } != null) throw NfcException(NfcFailure.IO)
                    nfc.leaves()
                    throw NfcException(NfcFailure.TAG_LOST)
                }
                "answer_on_close" -> {
                    closed.await()
                    Hex.parse(will.answer!!)
                }
                "freeze" -> awaitCancellation()
                else -> throw AssertionError("A fake card doesn't ${will.does}.")
            }
        } finally {
            closing = null
            nfc.dueAt = null
        }
    }

    override fun close() {
        connected = false
        closing?.complete(Unit)
    }

    private companion object {
        /** What takes the card's own time, which moves the clock. */
        val TIMED = setOf("answer", "lose", "fail", "stale")
    }
}
