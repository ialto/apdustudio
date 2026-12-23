// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** What the vectors don't cover of the codec: writing, framing, the phone's own texts. */
class CodecTest {
    private fun b(text: String) = Bytes.parse(text)!!

    private fun refused(line: String, from: End = End.PHONE): String = try {
        Codec.parse(line, from)
        fail("taken: $line")
        ""
    } catch (e: ProtocolException) {
        e.message!!
    }

    @Test
    fun eachMessageIsWrittenAsItIsRead() {
        val limits = Limits(65_279, true)
        val fromPhone = listOf(
            PairMessage(listOf(2), "0.1.0", "Pixel 6", limits, b("3C 7A 19 E2 05 8B 41 D6 0F 93 27 AE 5C 18 F4 6B")),
            PhoneHello(listOf(2), "0.1.0", "Pixel 6", null),
            ReaderMessage(ReaderState.NFC_STUCK),
            CardMessage(
                CardWord.IN, 1041, Cause.ARRIVED, Tech.A, uid = b("08 A1 23 45"), atr = b("3B 84 80 01 41 50 44 55 05"),
                historical = b("41 50 44 55"), atqa = b("04 00"), sak = b("20"), limits = limits,
            ),
            CardMessage(CardWord.IN, 1042, Cause.RESET, Tech.B, uid = b("A1 23 45 67"), atr = b("3B 88 80 01 A1 23 45 67 00 81 71 00 E0"), applicationData = b("A1 23 45 67"), protocolInfo = b("00 81 71"), limits = limits),
            CardMessage(
                CardWord.IN, 1043, Cause.ARRIVED, Tech.V, uid = b("A1 23 45 67 89 AB 41 F0"), atr = b("3B 8F 80 01 80 4F 0C A0 00 00 03 06 0B 00 00 00 00 00 00 63"),
                dsfid = b("00"), responseFlags = b("00"), limits = Limits(283, true), maxFrame = 253,
            ),
            CardMessage(CardWord.OUT, 1043),
            Response(1, Outcome.OK, b("90 00"), 1_850),
            Response(2, Outcome.INTERRUPTED, null, 0),
            Response(3, Outcome.TIMEOUT, null, 1_570_000, nfcTimeout = 1_568),
            Pong,
            Bye(ByeReason.STOPPED),
            ErrorMessage(ErrorCode.PROTOCOL, "A line longer than 262144 bytes."),
        )
        for (m in fromPhone) assertEquals(m, Codec.parse(Codec.write(m), End.PHONE))
        val info = PcInfo(2, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20", "10.0.0.5"))
        val fromPc = listOf(
            PcHello(info),
            Paired(info),
            Command(3, 1041, b("00 A4 04 00 06 F0 41 50 44 55 01 00"), 5_000, Show("SELECT", true, From.AGENT, false, 12)),
            Command(4, 1041, b("00 B0 00 00 00"), 5_000, Show("READ BINARY", true, From.SCRIPT, false, 13), reading = true),
            Cancel(3),
            Reset(4, 1041),
            Meaning(3, "Success"),
            Ping,
            ErrorMessage(ErrorCode.VERSION, "No version in common.", listOf(2)),
        )
        for (m in fromPc) assertEquals(m, Codec.parse(Codec.write(m), End.PC))
    }

    @Test
    fun theWrittenFormIsCompactWithTheFieldsInTheSpecificationsOrder() {
        assertEquals(
            """{"type":"response","id":1,"outcome":"ok","answer":"90 00","us":1850}""",
            Codec.write(Response(1, Outcome.OK, b("90 00"), 1_850)),
        )
        assertEquals("""{"type":"pong"}""", Codec.write(Pong))
    }

    /**
     * §9.1, §9.3: `reading` is written only when true, and read as false when absent, as an
     * older PC sends; `nfc_timeout` only when the phone shortened the NFC timeout.
     */
    @Test
    fun readingAndTheNfcTimeoutUsedAreWrittenOnlyWhenTheyApply() {
        val show = Show("READ BINARY", true, From.SCRIPT, false, 13)
        val reading = Codec.write(Command(4, 1041, b("00 B0 00 00 00"), 5_000, show, reading = true))
        assertTrue(reading.contains(""","timeout":5000,"reading":true,"show":"""))
        assertFalse(Codec.write(Command(4, 1041, b("00 B0 00 00 00"), 5_000, show)).contains("reading"))
        assertEquals(false, (Codec.parse(reading.replace(""","reading":true""", ""), End.PC) as Command).reading)
        assertEquals(
            """{"type":"response","id":3,"outcome":"timeout","us":1570000,"nfc_timeout":1568}""",
            Codec.write(Response(3, Outcome.TIMEOUT, null, 1_570_000, nfcTimeout = 1_568)),
        )
        assertTrue(refused(reading.replace(""""reading":true""", """"reading":1"""), End.PC).contains("reading"))
    }

    /** §9.3: `nfc_timeout` is read with a time out only; with another outcome it is ignored, whatever its value. */
    @Test
    fun theNfcTimeoutUsedIsReadWithATimeOutOnly() {
        assertEquals(
            Response(1, Outcome.FAILED, null, 187_000),
            Codec.parse("""{"type":"response","id":1,"outcome":"failed","us":187000,"nfc_timeout":"x"}""", End.PHONE),
        )
        assertEquals(
            Response(2, Outcome.OK, b("90 00"), 21_000),
            Codec.parse("""{"type":"response","id":2,"outcome":"ok","answer":"90 00","us":21000,"nfc_timeout":1568}""", End.PHONE),
        )
        assertTrue(refused("""{"type":"response","id":3,"outcome":"timeout","us":1568000,"nfc_timeout":"x"}""").contains("nfc_timeout"))
        assertTrue(refused("""{"type":"response","id":3,"outcome":"timeout","us":1568000,"nfc_timeout":0}""").contains("nfc_timeout"))
    }

    @Test
    fun aFieldThatDoesNotApplyIsDroppedNotKept() {
        val read = Codec.parse("""{"type":"card","state":"out","card":7,"atr":"3B","later":[1.5,{"x":null}]}""", End.PHONE)
        assertEquals(CardMessage(CardWord.OUT, 7), read)
    }

    @Test
    fun textsAreWrittenSafely() {
        val written = Codec.write(ErrorMessage(ErrorCode.PROTOCOL, "a\nb\u0001\u2028\"\\ é 📱 \uD800"))
        assertFalse(written.contains('\n'))
        assertEquals(ErrorMessage(ErrorCode.PROTOCOL, "a\nb\u0001\u2028\"\\ é 📱 \uFFFD"), Codec.parse(written, End.PHONE))
    }

    @Test
    fun thePhonesOwnTextsAreCutAtCodePoints() {
        val forty = "📱".repeat(41)
        assertEquals(40, LinkText.length(LinkText.own(forty, 40)))
        assertEquals("📱".repeat(40), LinkText.own(forty, 40))
        assertEquals("Pixel \uFFFD", LinkText.own("Pixel \uDC01", 40))
        assertEquals("Pixel 6", LinkText.cut("Pixel 6", 40))
    }

    @Test
    fun whatJsonAllowsButTheLinkDoesNot() {
        assertTrue(refused("{\"type\":\"pong\"}\r").contains("carriage return"))
        assertTrue(refused("\uFEFF{\"type\":\"pong\"}").isNotEmpty())
        assertTrue(refused("{\"type\":\"pong\"} {}").isNotEmpty())
        val deep = "{\"type\":\"pong\",\"x\":" + "[".repeat(16) + "]".repeat(16) + "}"
        assertTrue(refused(deep).contains("nested"))
        val fifteen = "{\"type\":\"pong\",\"x\":" + "[".repeat(15) + "]".repeat(15) + "}"
        assertEquals(Pong, Codec.parse(fifteen, End.PHONE))
        assertTrue(refused("{\"type\":\"reader\",\"state\":\"ready\",\"x\":\"a\u0001\"}").contains("control"))
    }

    /** A \u escape's digits are ASCII's: no other script's digits, no fullwidth letters. */
    @Test
    fun aUnicodeEscapeTakesAsciiHexDigitsOnly() {
        val pong = Codec.parse("{\"type\":\"pong\",\"x\":\"\\u006a\\u006B\"}", End.PHONE)
        assertEquals(Pong, pong)
        for (digits in listOf("\u0660\u0660\u0666\u0031", "\uFF10\uFF10\uFF16\uFF11", "\uFF26\uFF25\uFF26\uFF26", "00g1")) {
            assertTrue(digits, refused("{\"type\":\"pong\",\"x\":\"\\u$digits\"}").contains("hex"))
        }
    }

    @Test
    fun aRefusalNamesTheFieldNeverItsValue() {
        val why = refused("""{"type":"pair","versions":[1],"app":"0.1.0","device":"Pixel 6","token":"3C 7A 19"}""")
        assertTrue(why, why.contains("token"))
        assertFalse(why, why.contains("3C"))
    }

    @Test
    fun aMessageFromTheWrongEndIsSaidSo() {
        assertTrue(refused("""{"type":"command","id":1}""").contains("from the phone"))
        assertTrue(refused("""{"type":"bogus"}""", End.PC).contains("unknown type"))
    }

    private fun lines(bytes: ByteArray, max: Int = Codec.MAX_LINE) = LineReader(ByteArrayInputStream(bytes), max)

    @Test
    fun linesAreCutAtTheirLineFeed() {
        val reader = lines("{\"type\":\"pong\"}\n{\"type\":\"ping\"}\n".toByteArray())
        assertEquals(Pong, Codec.parse(reader.next()!!, End.PHONE))
        assertEquals(Ping, Codec.parse(reader.next()!!, End.PC))
        assertNull(reader.next())
    }

    @Test
    fun aLineOfTheLimitPassesAndOneByteMoreDoesNot() {
        val max = Codec.MAX_LINE
        val ok = ByteArray(max) { 'x'.code.toByte() }.also { it[max - 1] = 0x0A }
        assertEquals(max - 1, lines(ok).next()!!.size)
        val long = ByteArray(max + 1) { 'x'.code.toByte() }.also { it[max] = 0x0A }
        try {
            lines(long).next()
            fail("a line of ${max + 1} bytes")
        } catch (e: ProtocolException) {
            assertTrue(e.message!!.contains("longer"))
        }
        // Found once the limit is passed, before any line feed comes.
        try {
            lines(ByteArray(max + 10) { 'x'.code.toByte() }).next()
            fail("no line feed")
        } catch (e: ProtocolException) {
            assertTrue(e.message!!.contains("longer"))
        }
    }

    @Test
    fun anEmptyLineIsAnErrorAndAnEndInsideALineAnEnd() {
        try {
            lines("\n".toByteArray()).next()
            fail("an empty line")
        } catch (e: ProtocolException) {
            assertTrue(e.message!!.contains("empty"))
        }
        try {
            lines("{\"type\"".toByteArray()).next()
            fail("an end inside a line")
        } catch (e: java.io.EOFException) {
            assertTrue(e.message!!.contains("inside a line"))
        }
    }

    @Test
    fun aMessageIsWrittenWholeWithItsLineFeed() {
        val out = ByteArrayOutputStream()
        LineWriter(out).send(Pong)
        assertEquals("{\"type\":\"pong\"}\n", out.toString("UTF-8"))
    }
}
