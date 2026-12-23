// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.JsonArray
import com.ialto.apdustudio.link.JsonBoolean
import com.ialto.apdustudio.link.JsonNumber
import com.ialto.apdustudio.link.JsonObject
import com.ialto.apdustudio.link.JsonString
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals

/**
 * Android's reader mode, with the fake card of the transcripts (tests/phone-link/README.md): a
 * card comes and goes, and does at each call what its next [Will] says, on the test's clock: at
 * each `transceive` of an ISO-DEP card, at each call to the class that serves a storage card. A
 * call that no [Will] announced fails the test.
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

    companion object {
        /** A storage call's `do` of the app's tests, no transcript's: it throws `IllegalStateException`, the card staying. */
        const val NOT_CONNECTED = "not_connected"
    }
}

/**
 * What the fake card does at the next call, as `phone.card.will` says it. For a storage card:
 * [call], the call to its class, and [args], the arguments the phone must give it, as the
 * transcripts write them; [timeLimit], the class's limit that must be in force.
 */
class Will(
    val does: String,
    val apdu: String? = null,
    val answer: String? = null,
    val us: Long = 0,
    val nfcTimeout: Int? = null,
    val call: String? = null,
    val args: Map<String, String> = emptyMap(),
    val timeLimit: Int? = null,
) {
    companion object {
        /** A storage call's arguments, as a will or a vector's `calls` name them. */
        val ARGS = listOf("frame", "page", "block", "sector", "key_type", "key", "data")

        /** The will a `phone.card.will` line, or a vector's call, says. */
        fun of(line: JsonObject): Will {
            fun text(key: String) = (line.fields[key] as? JsonString)?.value
            fun number(key: String) = (line.fields[key] as? JsonNumber)?.text
            return Will(
                text("do")!!, text("apdu"), text("answer"), number("us")?.toLong() ?: 0, number("nfc_timeout")?.toInt(),
                text("call"), ARGS.mapNotNull { key -> (text(key) ?: number(key))?.let { key to it } }.toMap(), number("time_limit")?.toInt(),
            )
        }
    }
}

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
    /** Whether `IsoDep.connect()`, or the storage card's class's, succeeds while the card is there. */
    var connects: Boolean = true,
    /** A storage card's: what its class gives as `getMaxTransceiveLength()`. */
    val maxFrame: Int = 253,
    /** A storage card's that Android offers `MifareClassic` for: what that says. */
    val classic: ClassicFacts? = null,
    /** A storage card's that Android offers `MifareUltralight` for: its type. */
    val ultralight: UltralightType? = null,
    /** The class's own time limit, as `getTimeout()` gives it before the phone sets one. */
    val timeLimit: Int = 618,
) {
    /** The class that serves the card, as the phone chooses it (§8.2). */
    val served: Served = when {
        isoDep -> Served.ISO_DEP
        classic != null -> Served.MIFARE_CLASSIC
        ultralight != null -> Served.MIFARE_ULTRALIGHT
        tech == Tech.V -> Served.NFC_V
        tech == Tech.A -> Served.NFC_A
        tech == Tech.B -> Served.NFC_B
        else -> Served.NFC_F
    }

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
            bytes(dsfid), bytes(responseFlags), bytes(historical), bytes(hiLayerResponse), storage, served, classic, ultralight,
        )
        return FoundCard(facts, tag, tag.takeIf { isoDep }, tag.storage.takeIf { !isoDep })
    }

    companion object {
        /** The type A card of the transcripts. */
        fun typeA() = FieldCard(Tech.A, "08 A1 23 45", atqa = "04 00", sak = "20", historical = "41 50 44 55")

        /** A card of the transcripts' `setup` or `phone.card.arrives`, or of a vector: its fields (tests/phone-link/README.md). */
        fun of(c: JsonObject): FieldCard {
            fun text(key: String) = (c.fields[key] as? JsonString)?.value
            fun number(key: String) = (c.fields[key] as? JsonNumber)?.text?.toInt()
            fun obj(key: String) = c.fields[key] as? JsonObject
            val classic = obj("mifare_classic")?.let { m ->
                val type = ClassicType.valueOf((m.fields["type"] as JsonString).value.uppercase())
                ClassicFacts(type, (m.fields["size"] as JsonNumber).text.toInt(), (m.fields["blocks"] as JsonNumber).text.toInt())
            }
            val ultralight = obj("mifare_ultralight")?.let { UltralightType.valueOf((it.fields["type"] as JsonString).value.uppercase()) }
            return FieldCard(
                Tech.entries.first { it.word == text("tech") }, text("uid")!!,
                atqa = text("atqa"), sak = text("sak"),
                applicationData = text("application_data"), protocolInfo = text("protocol_info"),
                pmm = text("pmm"), systemCode = text("system_code"),
                dsfid = text("dsfid"), responseFlags = text("response_flags"),
                historical = text("historical"), hiLayerResponse = text("hi_layer_response"),
                storage = (c.fields["storage_classes"] as? JsonArray)?.items.orEmpty()
                    .map { w -> StorageClass.entries.first { it.word == (w as JsonString).value } }.toSet(),
                // A vector's ISO-DEP card doesn't say so.
                isoDep = (c.fields["iso_dep"] as? JsonBoolean)?.value ?: true,
                maxCommand = number("max_command") ?: 0,
                extended = (c.fields["extended"] as? JsonBoolean)?.value ?: false,
                maxFrame = number("max_frame") ?: 253,
                classic = classic,
                ultralight = ultralight,
                timeLimit = number("time_limit") ?: 618,
            )
        }
    }
}

/** A tag object of the NFC service, for one discovery of [card]: its ISO-DEP, or the class that serves a storage card, [storage]. */
private class FakeTag(private val nfc: FakeNfc, private val card: FieldCard) : TagPort, IsoDepPort {
    private var connected = false
    private var closing: CompletableDeferred<Unit>? = null

    /** The class's limit in force, as `getTimeout()` would give it: its own, till the phone sets another. */
    private var limit = card.timeLimit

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

    /** The class that serves a storage card: each call checks its will's arguments and time limit, then does as it says. */
    val storage = object : StoragePort {
        private val ownLimit = card.served !in listOf(Served.NFC_B, Served.NFC_V)

        override val maxTransceiveLength get() = card.maxFrame
        override val ownTimeoutMs get() = card.timeLimit.takeIf { ownLimit }

        override suspend fun connect() = this@FakeTag.connect()

        override suspend fun transceive(frame: ByteArray, limitMs: Int?) =
            call("transceive", mapOf("frame" to Hex.format(frame)), limitMs)!!

        override suspend fun readPages(page: Int, limitMs: Int?) = call("read_pages", mapOf("page" to "$page"), limitMs)!!

        override suspend fun writePage(page: Int, data: ByteArray, limitMs: Int?) {
            call("write_page", mapOf("page" to "$page", "data" to Hex.format(data)), limitMs)
        }

        override suspend fun authenticate(sector: Int, keyB: Boolean, key: ByteArray, limitMs: Int?): Boolean {
            val args = mapOf("sector" to "$sector", "key_type" to if (keyB) "B" else "A", "key" to Hex.format(key))
            return call("authenticate", args, limitMs, refuses = true) != null
        }

        override suspend fun readBlock(block: Int, limitMs: Int?) = call("read_block", mapOf("block" to "$block"), limitMs)!!

        override suspend fun writeBlock(block: Int, data: ByteArray, limitMs: Int?) {
            call("write_block", mapOf("block" to "$block", "data" to Hex.format(data)), limitMs)
        }

        override fun close() = this@FakeTag.close()

        /** The call [name]: what its will says, or null for an `authenticate` Android refuses. */
        private suspend fun call(name: String, args: Map<String, String>, limitMs: Int?, refuses: Boolean = false): ByteArray? {
            if (!connected) throw NfcException(NfcFailure.NOT_CONNECTED)
            if (!ownLimit && limitMs != null) throw AssertionError("$name: ${card.served.label} has no setTimeout, yet the phone set $limitMs ms")
            // `setTimeout`, when the phone gives a limit other than the one in force.
            if (limitMs != null) limit = limitMs
            val said = "$name $args"
            val will = card.wills.removeFirstOrNull() ?: throw AssertionError("A call no phone.card.will announced: $said")
            card.sent += said to (limitMs ?: 0)
            assertEquals("the call", will.call, name)
            for ((key, value) in will.args) {
                val sent = args[key] ?: throw AssertionError("$said: no $key")
                val same = if (key in NUMBERS) value == sent else Hex.format(Hex.parse(value)) == sent
                if (!same) assertEquals("$name's $key", value, sent)
            }
            if (will.args.keys != args.keys) assertEquals("$name's arguments", args.keys, will.args.keys)
            will.timeLimit?.let { assertEquals("the time limit in force at $said", it, limit) }
            val closed = CompletableDeferred<Unit>().also { closing = it }
            try {
                if (will.does in TIMED || will.does == "refuse") nfc.dueAt = nfc.clock() + will.us / 1000
                return when (will.does) {
                    "answer", "slow" -> {
                        delay(will.us / 1000)
                        will.answer?.let(Hex::parse) ?: ByteArray(0)
                    }
                    "refuse" -> {
                        if (!refuses) throw AssertionError("$name can't refuse")
                        delay(will.us / 1000)
                        null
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
                        nfc.found(card)
                        throw NfcException(NfcFailure.STALE)
                    }
                    // The class's limit bounds the call: NfcB and NfcV keep Android's own.
                    "hang" -> {
                        if (withTimeoutOrNull(limit + 2L) { closed.await() } != null) throw NfcException(NfcFailure.IO)
                        nfc.leaves()
                        throw NfcException(NfcFailure.TAG_LOST)
                    }
                    "answer_on_close" -> {
                        closed.await()
                        will.answer?.let(Hex::parse) ?: ByteArray(0)
                    }
                    "freeze" -> awaitCancellation()
                    FakeNfc.NOT_CONNECTED -> throw NfcException(NfcFailure.NOT_CONNECTED)
                    else -> throw AssertionError("A fake card doesn't ${will.does}.")
                }
            } finally {
                closing = null
                nfc.dueAt = null
            }
        }
    }

    private companion object {
        /** What takes the card's own time, which moves the clock. */
        val TIMED = setOf("answer", "lose", "fail", "stale")

        /** A storage call's arguments that are numbers, or a key's type; the others are bytes. */
        val NUMBERS = setOf("page", "block", "sector", "key_type")
    }
}
