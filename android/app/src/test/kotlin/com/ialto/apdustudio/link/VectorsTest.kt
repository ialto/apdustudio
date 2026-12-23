// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import com.ialto.apdustudio.nfc.ApduForm
import com.ialto.apdustudio.nfc.CardEngine
import com.ialto.apdustudio.nfc.Classify
import com.ialto.apdustudio.nfc.FakeNfc
import com.ialto.apdustudio.nfc.FieldCard
import com.ialto.apdustudio.nfc.Hex
import com.ialto.apdustudio.nfc.NfcFailure
import com.ialto.apdustudio.nfc.Pcsc
import com.ialto.apdustudio.nfc.Served
import com.ialto.apdustudio.nfc.Will
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate

/**
 * The vectors of `tests/phone-link/vectors.jsonl` that the codec, pairing and the card engine
 * compute, the same file ApduStudio's tests read (phone-link.md §14).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class VectorsTest {
    private val folder = File(System.getProperty("apdustudio.phoneLink") ?: error("run by Gradle, which names the folder"))

    private val vectors: List<Map<String, JsonValue>> by lazy {
        folder.resolve("vectors.jsonl").readLines(Charsets.UTF_8).filter { it.isNotBlank() }.map { (Json.parse(it) as JsonObject).fields }
    }

    private fun of(kind: String) = vectors.filter { (it["vector"] as JsonString).value == kind }.also {
        assertTrue("no vector $kind", it.isNotEmpty())
    }

    private fun Map<String, JsonValue>.text(name: String) = (getValue(name) as JsonString).value
    private fun Map<String, JsonValue>.flag(name: String) = (getValue(name) as JsonBoolean).value
    private fun Map<String, JsonValue>.int(name: String) = (getValue(name) as JsonNumber).text.toInt()
    private fun Map<String, JsonValue>.ints(name: String) = (getValue(name) as JsonArray).items.map { (it as JsonNumber).text.toInt() }
    private fun Map<String, JsonValue>.texts(name: String) = (getValue(name) as JsonArray).items.map { (it as JsonString).value }

    @Test
    fun messages() {
        for (v in of("message")) {
            val from = if (v.text("from") == "phone") End.PHONE else End.PC
            val line = if ("line_hex" in v) Hex.parse(v.text("line_hex")) else v.text("line").toByteArray(Charsets.UTF_8)
            val why = v.text("why")
            val message = try {
                Codec.parse(line, from)
            } catch (e: ProtocolException) {
                if (v.flag("valid")) fail("$why: refused, ${e.message}")
                continue
            }
            if (!v.flag("valid")) fail("$why: taken as $message")
            // What is read is written back as the same message.
            assertEquals(why, message, Codec.parse(Codec.write(message), from))
        }
    }

    @Test
    fun hex() {
        for (v in of("hex")) {
            val bytes = Bytes.parse(v.text("text"))
            assertEquals(v.text("text"), v.flag("valid"), bytes != null)
            if (bytes != null) assertEquals(v.int("bytes"), bytes.size)
        }
    }

    @Test
    fun clean() {
        for (v in of("clean")) {
            val raw = (Json.parse(v.text("json")) as JsonString).value
            assertEquals(v.text("why"), v.text("cleaned"), LinkText.clean(raw))
        }
    }

    @Test
    fun versions() {
        for (v in of("version")) {
            val choice = Versions.choose(v.ints("phone"), v.ints("pc"))
            when (val chosen = v["chosen"]) {
                is JsonNumber -> assertEquals(Versions.Choice.Chosen(chosen.text.toInt()), choice)
                else -> assertEquals(Versions.Choice.Update(if (v.text("update") == "app") End.PHONE else End.PC), choice)
            }
        }
    }

    @Test
    fun localAddresses() {
        for (v in of("local_address")) {
            assertEquals(v.text("address"), v.flag("local"), PcAddress.isLocal(v.text("address")))
        }
    }

    @Test
    fun pairingCodesRead() {
        for (v in of("pairing_read")) {
            val why = v.text("why")
            when (val read = PairingCode.read(v.text("text"))) {
                is PairingCode.Read.Ok -> {
                    assertEquals(why, "ok", v.text("result"))
                    assertEquals(why, code(v), read.code)
                }
                PairingCode.Read.NotACode -> assertEquals(why, "not_a_code", v.text("result"))
                PairingCode.Read.Newer -> assertEquals(why, "newer", v.text("result"))
                PairingCode.Read.NotLocal -> assertEquals(why, "not_local", v.text("result"))
            }
        }
        // The codes ApduStudio writes read back as what it wrote.
        for (v in of("pairing_qr")) {
            assertEquals(PairingCode.Read.Ok(code(v)), PairingCode.read(v.text("qr")))
        }
    }

    private fun code(v: Map<String, JsonValue>) =
        PairingCode(v.int("port"), Bytes.parse(v.text("token"))!!, Bytes.parse(v.text("fingerprint"))!!, v.texts("addresses"))

    private fun certificate(name: String): X509Certificate =
        folder.resolve(name).inputStream().use { CertificateFactory.getInstance("X.509").generateCertificate(it) as X509Certificate }

    @Test
    fun apduForms() {
        for (v in of("apdu")) {
            val form = ApduForm.of(Hex.parse(v.text("apdu")))
            assertEquals(v.text("apdu"), v.text("case"), form.case)
            assertEquals(v.text("apdu"), v.flag("extended"), form.extended)
            // A command of no case has no Nc; its Ne is taken as 256 (§9.2).
            if ("nc" in v) assertEquals(v.text("apdu"), v.int("nc"), form.nc)
            assertEquals(v.text("apdu"), if ("ne" in v) v.int("ne") else 256, form.ne)
        }
    }

    @Test
    fun nfcTimeouts() {
        for (v in of("nfc_timeout")) {
            assertEquals(v.text("apdu"), v.int("nfc_timeout"), ApduForm.nfcTimeout(v.int("timeout"), Hex.parse(v.text("apdu"))))
        }
    }

    @Test
    fun failuresClassified() {
        for (v in of("classify")) {
            val failure = when (v.text("exception")) {
                "TagLostException" -> NfcFailure.TAG_LOST
                "IOException" -> NfcFailure.IO
                "SecurityException" -> NfcFailure.STALE
                "IllegalStateException" -> NfcFailure.NOT_CONNECTED
                else -> error(v.text("exception"))
            }
            val outcome = Classify.outcome(failure, v.int("after_ms") * 1_000_000L, v.int("nfc_timeout"), v.flag("card_present_after"))
            assertEquals(v.toString(), v.text("outcome"), outcome.word)
        }
    }

    private fun Map<String, JsonValue>.bytes(name: String) = (this[name] as? JsonString)?.value?.let { Hex.parse(it) }

    /** A vector's card, as the fake NFC service would find it; an `atr` vector's ISO-DEP card gives no UID, which its ATR doesn't hold. */
    private fun Map<String, JsonValue>.facts() = FieldCard.of(JsonObject(mapOf("uid" to JsonString("")) + this)).tag(FakeNfc()).facts

    @Test
    fun atrs() {
        for (v in of("atr")) {
            assertEquals(v.toString(), v.text("atr"), Hex.format(Pcsc.atr(v.facts())))
        }
    }

    @Test
    fun classFf() {
        for (v in of("get_data")) {
            val card = v.facts()
            val apdu = Hex.parse(v.text("apdu"))
            // An ISO-DEP card's class FF commands are the phone's alone; a storage card's GET DATA is the same.
            val answer = if (card.served == Served.ISO_DEP) Pcsc.answerIsoDep(apdu, card) else Pcsc.getData(apdu, card)
            assertEquals("${v.text("tech")} ${v.text("apdu")}", v.text("answer"), Hex.format(answer))
        }
    }

    /**
     * A storage card's commands (§8.5 to §8.7), through the card engine on the fake NFC service:
     * one activation, and each step's calls, in order and no others, then the phone's answer.
     */
    @Test
    fun storage() {
        // Every vector runs, and every one that fails is told: one doesn't hide the others.
        val failed = mutableListOf<String>()
        for (v in of("storage")) try { storage(v) } catch (e: AssertionError) { failed += e.message ?: v.text("why") }
        if (failed.isNotEmpty()) fail("${failed.size} storage vectors failed:\n" + failed.joinToString("\n"))
    }

    /** One storage vector, on its own card engine and fake card. */
    private fun storage(v: Map<String, JsonValue>) {
        runTest {
            val why = v.text("why")
            val nfc = FakeNfc().apply { clock = { testScheduler.currentTime } }
            val card = FieldCard.of(JsonObject(v))
            nfc.arrives(card)
            val engine = CardEngine(backgroundScope, nfc, { testScheduler.currentTime * 1_000_000 }, firstNumber = 1, keptLimits = null)
            engine.resumed()
            runCurrent()
            var number: Long? = null
            engine.attach { m -> if (m is CardMessage && m.state == CardWord.IN) number = m.card }
            advanceTimeBy(CardEngine.SETTLE_MS)
            runCurrent()
            val told = number ?: throw AssertionError("$why: the card wasn't told")
            for ((i, step) in (v.getValue("steps") as JsonArray).items.withIndex()) {
                val s = (step as JsonObject).fields
                val at = "$why, step ${i + 1}, ${s.text("apdu")}"
                for (call in (s.getValue("calls") as JsonArray).items) card.will(Will.of(call as JsonObject))
                val timeout = (s["timeout"] as? JsonNumber)?.text?.toInt() ?: 5000
                val show = Show("", false, From.SCRIPT, false, i + 1L)
                val response = engine.command(Command(i + 1L, told, Bytes(Hex.parse(s.text("apdu"))), timeout, show))
                assertEquals(at, Outcome.OK, response.outcome)
                assertEquals(at, s.text("answer"), Hex.format(response.answer!!.toByteArray()))
                assertTrue("$at: calls not made, ${card.wills.map { it.call }}", card.wills.isEmpty())
            }
        }
    }

    @Test
    fun fingerprints() {
        for (v in of("fingerprint")) {
            val spki = certificate(v.text("certificate")).publicKey.encoded
            assertEquals(v.text("spki"), Hex.format(spki))
            assertEquals(v.text("sha256"), Fingerprints.of(spki).toString())
            assertEquals(v.text("sha256"), Hex.format(MessageDigest.getInstance("SHA-256").digest(spki)))
        }
    }

    @Test
    fun comparisonValues() {
        for (v in of("comparison")) {
            val token = Bytes.parse(v.text("token"))
            assertNotNull(token)
            val pc = Fingerprints.of(certificate(v.text("pc_certificate")).publicKey.encoded)
            val phone = Fingerprints.of(certificate(v.text("phone_certificate")).publicKey.encoded)
            assertEquals(v.text("hashed"), Hex.format(Fingerprints.hashed(token!!, pc, phone)))
            assertEquals(v.text("value"), Fingerprints.comparison(token, pc, phone))
        }
    }
}
