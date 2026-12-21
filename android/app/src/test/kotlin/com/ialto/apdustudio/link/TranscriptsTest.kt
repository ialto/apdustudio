// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.FakeNfc
import com.ialto.apdustudio.nfc.FieldCard
import com.ialto.apdustudio.nfc.NfcPower
import com.ialto.apdustudio.nfc.Will
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * The transcripts of `tests/phone-link`, replayed on the phone's side as their README says: the
 * app's own link ([PhoneLink]) and card engine ([CardEngine]), with fakes for what lies outside
 * them: the PC's end of each connection, the transport, the NFC service and the clock. The
 * PC's harness replays the same files.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(Parameterized::class)
class TranscriptsTest(private val name: String) {
    @Test
    fun replays() = runTest { replay(name, texts(name)) }

    companion object {
        /** Every transcript the phone replays: `replay` names it. */
        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun transcripts(): List<String> {
            val files = PhoneLinkFiles.folder.listFiles { f -> f.name.endsWith(".jsonl") && f.name != "vectors.jsonl" }!!
            return files.filter { f ->
                val header = Json.parse(f.useLines { it.first() }) as JsonObject
                (header["replay"] as JsonArray).items.contains(JsonString("phone"))
            }.map { it.name.removeSuffix(".jsonl") }.sorted()
        }
    }
}

/** The harness itself: a phone that strays from its transcript fails the replay, and says where. */
@OptIn(ExperimentalCoroutinesApi::class)
class TranscriptsHarnessTest {
    private fun strays(name: String, change: (MutableList<String>) -> Unit): String {
        val texts = texts(name).toMutableList().also(change)
        val failure = runCatching { runTest { replay(name, texts) } }.exceptionOrNull()
        return (failure as? AssertionError)?.message ?: throw AssertionError("$name, changed, replayed without a failure ($failure)")
    }

    private fun MutableList<String>.edit(index: Int, from: String, to: String) {
        if (from !in this[index]) throw AssertionError("line ${index + 1} has no $from")
        this[index] = this[index].replace(from, to)
    }

    private fun MutableList<String>.lineWith(part: String) = indexOfFirst { part in it }.also { if (it < 0) throw AssertionError("no line has $part") }

    @Test
    fun anotherAnswerFails() {
        val why = strays("link") { it.edit(it.lineWith("\"phone\": {\"type\": \"response\", \"id\": 2"), "DF 20 01 2A 90 00", "6A 82") }
        assertTrue(why, why.startsWith("link.jsonl:") && "the phone sent" in why)
    }

    @Test
    fun aDurationWhereTheLineSaysZeroFails() {
        strays("link") { it.edit(it.lineWith("\"phone\": {\"type\": \"response\", \"id\": 1"), "\"us\": 18042", "\"us\": 0") }
    }

    @Test
    fun aMessageTheTranscriptDoesntHaveFails() {
        val why = strays("link") { it.removeAt(it.lastIndex) }
        assertTrue(why, "after the transcript's last line" in why)
    }

    @Test
    fun aMessageThePhoneDoesntSendFails() {
        val why = strays("keepalive") { it.add("{\"phone\": {\"type\": \"ping\"}}") }
        assertTrue(why, "the phone sent nothing" in why)
    }

    @Test
    fun anotherCaseToldFails() {
        val why = strays("pair-refused") { it.edit(it.lineWith("\"told\": \"refused\""), "refused\"", "no_answer\"") }
        assertTrue(why, "not NO_ANSWER" in why)
    }

    @Test
    fun aTransceiveNoWillAnnouncedFails() {
        strays("link") { it.removeAt(it.lineWith("\"do\": \"answer\", \"apdu\": \"00 CA DF 20 00\"")) }
    }
}

/** A transcript's lines, as its file holds them. */
private fun texts(name: String) = PhoneLinkFiles.folder.resolve("$name.jsonl").readLines(Charsets.UTF_8)

/** Replays the transcript [name] whose lines are [texts]. */
@OptIn(ExperimentalCoroutinesApi::class)
private fun TestScope.replay(name: String, texts: List<String>) {
    val lines = texts.withIndex().filter { it.value.isNotBlank() }.map { (index, text) -> Line(index + 1, Json.parse(text) as JsonObject) }
    Replay(this, name, lines).run()
}

private class Line(val number: Int, val json: JsonObject)

private operator fun JsonObject.get(key: String): JsonValue? = fields[key]

private fun JsonObject.text(key: String) = (this[key] as JsonString).value

private fun JsonObject.textOrNull(key: String) = (this[key] as? JsonString)?.value

private fun JsonObject.long(key: String) = (this[key] as JsonNumber).text.toLong()

private fun JsonObject.bool(key: String) = (this[key] as JsonBoolean).value

/** One transcript, replayed through the phone's link on [test]'s clock. */
@OptIn(ExperimentalCoroutinesApi::class)
private class Replay(private val test: TestScope, private val name: String, lines: List<Line>) {
    private val header = lines.first().json
    private val steps = lines.drop(1)
    private val setup = header["setup"] as JsonObject
    private val pc = setup["pc"] as JsonObject
    private val phoneSetup = setup["phone"] as JsonObject

    private val nfc = FakeNfc()
    private val transport = ReplayTransport(PhoneLinkFiles.fingerprint(phoneSetup.text("cert")))
    private val store = MemoryPcStore((phoneSetup["paired_pcs"] as JsonArray).items.map { kept(it as JsonObject) })
    private val localNetwork = FakeLocalNetwork(granted = phoneSetup.textOrNull("local_network") != "not_asked")
    private lateinit var engine: CardEngine
    private lateinit var phone: PhoneLink

    /** The connection of the last `tls`, which the lines' messages are on. */
    private var connection: ReplayConnection? = null

    /** The card that came last, which `phone.card.will` speaks of when none is in the field. */
    private var lastCard: FieldCard? = null

    /** Where a failure is: the transcript and its line. */
    private var at = "$name.jsonl"

    fun run() = with(test) {
        (phoneSetup["card"] as? JsonObject)?.let { nfc.arrives(card(it)) }
        nfc.clock = { testScheduler.currentTime }
        engine = CardEngine(
            backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 },
            firstNumber = phoneSetup.long("next_card"),
            keptLimits = (phoneSetup["limits"] as? JsonObject)?.let { Limits(it.long("max_command").toInt(), it.bool("extended")) },
        )
        engine.resumed()
        val versions = (phoneSetup["versions"] as JsonArray).items.map { (it as JsonNumber).text.toInt() }
        phone = PhoneLink(
            backgroundScope, transport, store,
            PhoneSelf(phoneSetup.text("device"), phoneSetup.text("app"), versions) { engine.limits.value },
            localNetwork, engine, { testScheduler.currentTime }, { WALL + testScheduler.currentTime },
        )
        runCurrent()
        val own = steps.filter { mine(it.json) && it.json["note"] == null }
        // A paired phone with no pairing in its transcript links at once.
        if ((own.firstOrNull()?.json?.get("event") as? JsonString)?.value == "tls") phone.link()
        runCurrent()
        val lines = steps.filter { mine(it.json) }
        for ((i, line) in lines.withIndex()) {
            at = "$name.jsonl:${line.number}"
            step(line.json)
            // The person acting right after a PC's message acts before the phone answers it:
            // both come in the same instant, and the next line shows what the phone sends then.
            val next = lines.getOrNull(i + 1)?.json
            if (line.json["pc"] != null && (next?.get("event") as? JsonString)?.value?.startsWith("phone.person.") == true) continue
            runCurrent()
        }
        at = "$name.jsonl, at its end"
        runCurrent()
        connection?.next()?.let { fail("the phone sent ${Codec.write(it)} after the transcript's last line") }
        transport.pending?.let { fail("the phone connects to ${it.addresses} again, which the transcript doesn't show") }
    }

    /** Connection 1's lines: the phone of `setup` plays no other. */
    private fun mine(line: JsonObject) = (line["conn"] as? JsonNumber)?.text?.let { it == "1" } ?: true

    private fun TestScope.step(line: JsonObject) {
        val fromPc = line["pc"]
        val fromPhone = line["phone"]
        val event = (line["event"] as? JsonString)?.value
        when {
            fromPc != null -> fromPc(fromPc)
            fromPhone != null -> expect(fromPhone as JsonObject)
            event == null -> Unit
            event.startsWith("pc.") -> Unit
            event == "tls" -> tls(line)
            event == "closed" -> closed(line.text("by"))
            event == "oversized" -> if (line.text("by") == "pc") {
                current().fail(ProtocolException("A line of ${line.long("bytes")} bytes, longer than ${Codec.MAX_LINE}."))
            }
            event == "wait" -> advanceTimeBy(line.long("ms"))
            event == "tcp" -> fail("the phone's harness doesn't play tcp")
            else -> phoneEvent(event, line)
        }
    }

    /** The PC's message: what its line holds, as the phone's connection reads it. */
    private fun fromPc(message: JsonValue) {
        val connection = current()
        try {
            connection.pc(Codec.parse(Json.write(message), End.PC))
        } catch (e: ProtocolException) {
            // A message the phone doesn't read: its connection reports it so.
            connection.fail(e)
        }
    }

    /** The phone's message: the next one it sends, which the card's own time may bring. */
    private fun TestScope.expect(expected: JsonObject) {
        val connection = current()
        runCurrent()
        var sent = connection.next()
        while (sent == null) {
            // The card's own time, or the time a card laid takes to settle (§8.2).
            val due = listOfNotNull(nfc.dueAt, engine.settlesAtMs).minOrNull()
                ?: fail("the phone sent nothing; the transcript has ${Json.write(expected)}")
            advanceTimeBy(maxOf(0, due - testScheduler.currentTime))
            runCurrent()
            sent = connection.next()
        }
        val actual = Codec.json(sent)
        if (!matches(expected, actual, null, null)) fail("the phone sent ${Json.write(actual)}; the transcript has ${Json.write(expected)}")
    }

    private fun TestScope.tls(line: JsonObject) {
        runCurrent()
        val call = transport.pending ?: fail("the phone didn't connect")
        val address = line.text("address")
        if (address !in call.addresses || line.long("port").toInt() != call.port) {
            fail("the phone connects to ${call.addresses}, port ${call.port}, not $address, port ${line.long("port")}")
        }
        if (line.text("phone_cert") != phoneSetup.text("cert")) fail("the phone presents its own certificate, not ${line.text("phone_cert")}")
        val pcKey = PhoneLinkFiles.fingerprint(line.text("pc_cert"))
        val pinned = call.pin == pcKey
        when (val result = line.text("result")) {
            "ok", "pc_refuses" -> {
                if (!pinned) fail("the phone pinned ${call.pin}, not the key of ${line.text("pc_cert")}: its check would fail")
                val next = ReplayConnection(address)
                // TLS 1.3: the phone's handshake ends before the PC judges its key; the alert
                // comes at the first read, and what the phone wrote is lost (Transport's contract).
                if (result == "pc_refuses") next.refuse()
                connection = next
                call.result.complete(next)
            }
            // An alert before the PC's key is proven isn't the PC's: the TLS layer reports a PC not reached (§3.4).
            "access_denied_in_handshake" -> call.result.completeExceptionally(LinkFailure.Unreachable("The TLS handshake with $address failed."))
            "phone_refuses" -> {
                if (pinned) fail("the phone pinned the key of ${line.text("pc_cert")}: its check would pass")
                call.result.completeExceptionally(LinkFailure.OtherKey(address))
            }
            else -> fail("a tls result the harness doesn't know: $result")
        }
    }

    private fun TestScope.closed(by: String) {
        when (by) {
            "phone" -> {
                runCurrent()
                if (!current().closed) fail("the phone didn't close the connection")
            }
            "pc", "network" -> current().drop()
            else -> fail("closed by $by")
        }
    }

    private fun TestScope.phoneEvent(event: String, line: JsonObject) {
        when (event) {
            "phone.scan" -> phone.scan(line.text("code"))
            "phone.card.arrives" -> nfc.arrives(card(line).also { lastCard = it })
            "phone.card.leaves" -> {
                nfc.leaves()
                // The engine notices within a second (§8.2); messages and events take no time.
                backgroundScope.launch { engine.checkPresence() }
            }
            "phone.card.will" -> {
                val card = nfc.card ?: lastCard ?: fail("phone.card.will with no card")
                val us = (line["us"] as? JsonNumber)?.text?.toLong() ?: 0
                val nfcTimeout = (line["nfc_timeout"] as? JsonNumber)?.text?.toInt()
                card.will(Will(line.text("do"), line.textOrNull("apdu"), line.textOrNull("answer"), us, nfcTimeout))
            }
            "phone.person.stop" -> phone.stop()
            "phone.person.forget" -> phone.forget(kept()?.fingerprint ?: fail("the phone keeps no PC to forget"))
            "phone.person.local_network" -> localNetwork.answer(line.bool("allow"))
            "phone.app.away" -> engine.paused()
            "phone.app.back" -> engine.resumed()
            "phone.nfc.off", "phone.nfc.on" -> {
                nfc.power = if (event == "phone.nfc.on") NfcPower.ON else NfcPower.OFF
                engine.powerChanged()
            }
            "phone.expect" -> check(line)
            else -> fail("an event the harness doesn't know: $event")
        }
    }

    private fun TestScope.check(line: JsonObject) {
        runCurrent()
        // A check the harness doesn't know, or of the wrong kind, fails: it would pass unchecked.
        (line.fields.keys - EXPECTED).firstOrNull()?.let { fail("a phone.expect check the harness doesn't know: $it") }
        line["paired"]?.let { paired ->
            val value = (paired as? JsonBoolean)?.value ?: fail("phone.expect's paired is ${Json.write(paired)}, not true or false")
            if ((kept() != null) != value) fail("the phone ${if (value) "doesn't keep" else "keeps"} ${pc.text("name")}")
        }
        checked(line, "update")?.let {
            if (phone.told.value?.case != Told.Case.UPDATE_APP) fail("the phone told ${phone.told.value}, not to update the app")
        }
        checked(line, "shows")?.let {
            if (phone.comparison != it) fail("the phone shows ${phone.comparison}, not $it")
        }
        checked(line, "told")?.let {
            val case = Told.Case.valueOf(it.uppercase())
            if (phone.told.value?.case != case) fail("the phone told ${phone.told.value?.case}, not $case")
        }
    }

    /** A phone.expect check that must be text, or null when the line doesn't make it. */
    private fun checked(line: JsonObject, key: String): String? = line[key]?.let {
        (it as? JsonString)?.value ?: fail("phone.expect's $key is ${Json.write(it)}, not text")
    }

    /** What a phone.expect line may check, besides its event. */
    private val EXPECTED = setOf("event", "paired", "update", "shows", "told")

    /** The PC of the transcript, if the phone keeps it. */
    private fun kept() = store.all().firstOrNull { it.name == pc.text("name") }

    private fun current() = connection ?: fail("no connection yet")

    private fun fail(why: String): Nothing = throw AssertionError("$at: $why")

    private fun card(c: JsonObject) = FieldCard(
        Tech.entries.first { it.word == c.text("tech") }, c.text("uid"),
        atqa = c.textOrNull("atqa"), sak = c.textOrNull("sak"),
        applicationData = c.textOrNull("application_data"), protocolInfo = c.textOrNull("protocol_info"),
        pmm = c.textOrNull("pmm"), systemCode = c.textOrNull("system_code"),
        dsfid = c.textOrNull("dsfid"), responseFlags = c.textOrNull("response_flags"),
        historical = c.textOrNull("historical"), hiLayerResponse = c.textOrNull("hi_layer_response"),
        storage = (c["storage_classes"] as? JsonArray)?.items.orEmpty()
            .map { w -> StorageClass.entries.first { it.word == (w as JsonString).value } }.toSet(),
        isoDep = c.bool("iso_dep"),
        maxCommand = (c["max_command"] as? JsonNumber)?.text?.toInt() ?: 0,
        extended = (c["extended"] as? JsonBoolean)?.value ?: false,
    )

    private fun kept(p: JsonObject) = KeptPc(
        Bytes.parse(p.text("fingerprint"))!!, p.text("pc"), p.long("port").toInt(),
        (p["addresses"] as JsonArray).items.map { (it as JsonString).value }, WALL, null,
    )

    companion object {
        const val WALL = 1_797_000_000_000L

        /**
         * Whether a message matches its line: the same fields, equal values, but for the loose
         * ones (`text`, `app`, `show.name`, and `us` but a 0), which must only be there with
         * their type.
         */
        fun matches(expected: JsonValue, actual: JsonValue, key: String?, parent: String?): Boolean = when {
            key == "us" -> actual is JsonNumber && ((expected as JsonNumber).text != "0" || actual.text == "0")
            key == "text" || key == "app" || (parent == "show" && key == "name") -> actual is JsonString
            expected is JsonObject -> actual is JsonObject && expected.fields.keys == actual.fields.keys &&
                expected.fields.all { (k, v) -> matches(v, actual.fields.getValue(k), k, key) }
            expected is JsonArray -> actual is JsonArray && expected.items.size == actual.items.size &&
                expected.items.indices.all { matches(expected.items[it], actual.items[it], null, key) }
            else -> expected == actual
        }
    }
}

/** The transport of the transcripts: each connection waits for its `tls` line. */
private class ReplayTransport(private val mine: Bytes) : Transport {
    class Call(val addresses: List<String>, val port: Int, val pin: Bytes) {
        val result = CompletableDeferred<Connection>()
    }

    /** The connection the phone is making, until its `tls` line. */
    var pending: Call? = null
        private set

    override suspend fun fingerprint() = mine

    override suspend fun connect(addresses: List<String>, port: Int, pin: Bytes): Connection {
        val call = Call(addresses, port, pin)
        pending = call
        try {
            return call.result.await()
        } finally {
            if (pending === call) pending = null
        }
    }
}

/** A connection whose PC the transcript plays. What the phone writes after a drop is lost. */
private class ReplayConnection(override val address: String) : Connection {
    private val incoming = Channel<Any>(Channel.UNLIMITED)
    private val outgoing = ArrayDeque<Message>()

    var closed = false
        private set
    private var dropped = false

    fun pc(message: Message) {
        incoming.trySend(message)
    }

    /** The phone's next read fails so. */
    fun fail(failure: Throwable) {
        incoming.trySend(failure)
    }

    /** The PC or the network ends the connection, with no `bye`. */
    fun drop() {
        dropped = true
        incoming.trySend(LinkFailure.Ended("The connection ended."))
    }

    /** The PC refuses the phone with TLS's `access_denied`. */
    fun refuse() {
        dropped = true
        incoming.trySend(LinkFailure.Refused())
    }

    /** The phone's next message, if it sent one. */
    fun next(): Message? = outgoing.removeFirstOrNull()

    override suspend fun receive(): Message {
        if (closed) throw LinkFailure.Ended("closed")
        val next = incoming.receive()
        if (next is Throwable) throw next
        return next as Message
    }

    override suspend fun send(message: Message) {
        if (closed) throw LinkFailure.Ended("closed")
        if (!dropped) outgoing.addLast(message)
    }

    override fun close() {
        closed = true
        incoming.trySend(LinkFailure.Ended("closed"))
    }
}
