// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import com.ialto.apdustudio.nfc.Hex

/** Bytes as the link writes them (phone-link.md §5.2), compared by their content. */
class Bytes(bytes: ByteArray) {
    private val value = bytes.copyOf()
    val size: Int get() = value.size

    fun toByteArray(): ByteArray = value.copyOf()

    override fun equals(other: Any?) = other is Bytes && value.contentEquals(other.value)

    override fun hashCode() = value.contentHashCode()

    /** The link's form: upper-case hex pairs, one space between them. */
    override fun toString() = Hex.format(value)

    companion object {
        /** Reads the link's form only: no lower case, no other spacing; null for anything else. */
        fun parse(text: String): Bytes? {
            if (text.isEmpty()) return Bytes(ByteArray(0))
            if (text.length % 3 != 2) return null
            val out = ByteArray((text.length + 1) / 3)
            for (k in out.indices) {
                val hi = digit(text[3 * k])
                val lo = digit(text[3 * k + 1])
                if (hi < 0 || lo < 0) return null
                if (3 * k + 2 < text.length && text[3 * k + 2] != ' ') return null
                out[k] = ((hi shl 4) or lo).toByte()
            }
            return Bytes(out)
        }

        private fun digit(c: Char) = when (c) {
            in '0'..'9' -> c - '0'
            in 'A'..'F' -> c - 'A' + 10
            else -> -1
        }
    }
}

/** Which end sends a message. */
enum class End { PHONE, PC }

/** A word of a field's list (§5.2), as it is written. */
interface Word {
    val word: String
}

enum class ReaderState(override val word: String) : Word { READY("ready"), AWAY("away"), NFC_OFF("nfc_off"), NFC_STUCK("nfc_stuck") }

enum class CardWord(override val word: String) : Word { IN("in"), OUT("out") }

enum class Cause(override val word: String) : Word { ARRIVED("arrived"), RESET("reset") }

enum class Tech(override val word: String) : Word { A("A"), B("B"), F("F"), V("V") }

/**
 * A class Android offers for a card's memory ([androidName], in `Tag.getTechList()`), by its
 * open word in `storage_classes` (§6.1): a word of this form that this version doesn't know is
 * ignored, not refused.
 */
enum class StorageClass(override val word: String, val androidName: String) : Word {
    MIFARE_CLASSIC("mifare_classic", "android.nfc.tech.MifareClassic"),
    MIFARE_ULTRALIGHT("mifare_ultralight", "android.nfc.tech.MifareUltralight"),
}

enum class Outcome(override val word: String) : Word {
    OK("ok"), LOST("lost"), TIMEOUT("timeout"), FAILED("failed"), STALE("stale"), NO_CARD("no_card"),
    TOO_LONG("too_long"), CANCELLED("cancelled"), INTERRUPTED("interrupted"), NFC_STUCK("nfc_stuck"),
}

enum class From(override val word: String) : Word { PERSON("person"), SCRIPT("script"), AGENT("agent") }

enum class ByeReason(override val word: String) : Word {
    STOPPED("stopped"), CLOSING("closing"), FORGOTTEN("forgotten"), REPLACED("replaced"), SILENT("silent"),
}

enum class ErrorCode(override val word: String) : Word {
    VERSION("version"), NOT_PAIRED("not_paired"), NO_PAIRING("no_pairing"), WRONG_CODE("wrong_code"),
    PAIRING_STOPPED("pairing_stopped"), REFUSED("refused"), NO_ANSWER("no_answer"), NO_RESPONSE("no_response"),
    PROTOCOL("protocol"),
}

/** The phone's limits (§6.1): the longest command it sends, and whether in extended form. */
data class Limits(val maxCommand: Int, val extended: Boolean)

/** One message of the link (§6). */
sealed interface Message {
    val type: String
}

/** From the phone, the first message of a pairing connection. */
data class PairMessage(val versions: List<Int>, val app: String, val device: String, val limits: Limits?, val token: Bytes) : Message {
    override val type get() = "pair"
}

/** From the phone, the first message of a link. */
data class PhoneHello(val versions: List<Int>, val app: String, val device: String, val limits: Limits?) : Message {
    override val type get() = "hello"
}

data class ReaderMessage(val state: ReaderState) : Message {
    override val type get() = "reader"
}

/**
 * A card came, left, or was activated again (§6.1). Only the fields of its case are kept: a
 * field that doesn't apply is ignored on reading, and never written.
 */
data class CardMessage(
    val state: CardWord,
    val card: Long,
    val cause: Cause? = null,
    val tech: Tech? = null,
    val uid: Bytes? = null,
    val atr: Bytes? = null,
    val historical: Bytes? = null,
    val atqa: Bytes? = null,
    val sak: Bytes? = null,
    val applicationData: Bytes? = null,
    val protocolInfo: Bytes? = null,
    val pmm: Bytes? = null,
    val systemCode: Bytes? = null,
    val dsfid: Bytes? = null,
    val responseFlags: Bytes? = null,
    val limits: Limits? = null,
    /** A storage card's longest frame (§8.5): its presence says the card is one; an ISO-DEP card has none. */
    val maxFrame: Int? = null,
    /** Optional: a type B card's answer to ATTRIB beyond its first byte, never empty. */
    val hiLayerResponse: Bytes? = null,
    /** Optional: the classes this end knows among those given, never empty. */
    val storageClasses: List<StorageClass>? = null,
) : Message {
    override val type get() = "card"
}

/** [nfcTimeout]: with `timeout`, the NFC timeout used, when the phone shortened it after a failed command (§9.3). */
data class Response(val id: Long, val outcome: Outcome, val answer: Bytes?, val us: Long, val nfcTimeout: Int? = null) : Message {
    override val type get() = "response"
}

data object Pong : Message {
    override val type get() = "pong"
}

/** What the PC says of itself as a link starts (§6.2). */
data class PcInfo(val version: Int, val app: String, val pc: String, val port: Int, val addresses: List<String>)

/** From the PC, the answer to `hello`: the link starts. */
data class PcHello(val info: PcInfo) : Message {
    override val type get() = "hello"
}

/** From the PC, the answer to `pair` once the person accepted: the link starts. */
data class Paired(val info: PcInfo) : Message {
    override val type get() = "paired"
}

/** What ApduStudio's window shows of a command, for the phone's screen only (§9.5). */
data class Show(val name: String, val reads: Boolean, val from: From, val approved: Boolean, val exchange: Long)

/**
 * [reading]: the PC counts it as a command that only reads, as its guard does; the phone may
 * then shorten its NFC timeout after a failed command (§9.3), and uses it for nothing else.
 */
data class Command(val id: Long, val card: Long, val apdu: Bytes, val timeout: Int, val show: Show, val reading: Boolean = false) : Message {
    override val type get() = "command"
}

data class Cancel(val id: Long) : Message {
    override val type get() = "cancel"
}

data class Reset(val id: Long, val card: Long) : Message {
    override val type get() = "reset"
}

data class Meaning(val id: Long, val text: String) : Message {
    override val type get() = "meaning"
}

data object Ping : Message {
    override val type get() = "ping"
}

data class Bye(val reason: ByeReason) : Message {
    override val type get() = "bye"
}

data class ErrorMessage(val code: ErrorCode, val text: String, val versions: List<Int>? = null) : Message {
    override val type get() = "error"
}

/**
 * Messages read and written (§5, §6). Reading checks a line as the receiver must: a field it
 * doesn't know, or one that doesn't apply to the message's case, is ignored whatever its value;
 * anything else wrong is a [ProtocolException].
 */
object Codec {
    /** The longest line, its line feed included (§5.1). */
    const val MAX_LINE = 262_144

    /** The longest open word (§5.2). */
    const val MAX_OPEN_WORD = 32

    const val MAX_INTEGER = (1L shl 53) - 1
    const val MAX_COMMAND = 65_544
    const val MAX_ANSWER = 65_538

    /** A storage card's longest frame: with the 30 bytes a transparent exchange puts around it, [MAX_COMMAND] (§6.1). */
    const val MAX_FRAME = 65_514

    fun parse(line: ByteArray, from: End): Message = parse(Json.utf8(line), from)

    fun parse(line: String, from: End): Message {
        val root = Json.parse(line) as? JsonObject ?: throw ProtocolException("The line isn't a JSON object.")
        val f = Fields(root.fields, "")
        val type = f.text("type", 1, 64)
        return when (from) {
            End.PHONE -> when (type) {
                "pair" -> PairMessage(f.versions("versions"), f.text("app", 1, 32), f.text("device", 1, 40), f.limits(), f.bytes("token", 16, 16))
                "hello" -> PhoneHello(f.versions("versions"), f.text("app", 1, 32), f.text("device", 1, 40), f.limits())
                "reader" -> ReaderMessage(f.word("state", ReaderState.entries))
                "card" -> card(f)
                "response" -> {
                    val outcome = f.word("outcome", Outcome.entries)
                    Response(
                        f.integer("id"),
                        outcome,
                        if (f.has("answer")) f.bytes("answer", 2, MAX_ANSWER) else null,
                        f.integer("us"),
                        // Only a time out has it; with another outcome it is ignored, whatever its value (§9.3).
                        if (outcome == Outcome.TIMEOUT && f.has("nfc_timeout")) f.integer("nfc_timeout", 1, Int.MAX_VALUE.toLong()).toInt() else null,
                    )
                }
                "pong" -> Pong
                else -> either(type, f, "phone")
            }
            End.PC -> when (type) {
                "hello" -> PcHello(pcInfo(f))
                "paired" -> Paired(pcInfo(f))
                "command" -> Command(
                    f.integer("id", 1),
                    f.integer("card", 1),
                    f.bytes("apdu", 4, MAX_COMMAND),
                    f.integer("timeout", 1, 600_000).toInt(),
                    show(f.obj("show")),
                    f.has("reading") && f.boolean("reading"),
                )
                "cancel" -> Cancel(f.integer("id"))
                "reset" -> Reset(f.integer("id", 1), f.integer("card", 1))
                "meaning" -> Meaning(f.integer("id"), f.text("text", 0, 500))
                "ping" -> Ping
                else -> either(type, f, "PC")
            }
        }
    }

    private fun either(type: String, f: Fields, end: String): Message = when (type) {
        "bye" -> Bye(f.word("reason", ByeReason.entries))
        "error" -> {
            val code = f.word("code", ErrorCode.entries)
            ErrorMessage(code, f.text("text", 0, 500), if (code == ErrorCode.VERSION) f.versions("versions") else null)
        }
        in TYPES -> throw ProtocolException("A message of type $type from the $end, which never sends it.")
        else -> throw ProtocolException("An unknown type of message.")
    }

    private val TYPES = setOf(
        "pair", "hello", "reader", "card", "response", "pong", "paired", "command", "cancel", "reset", "meaning", "ping", "bye", "error",
    )

    private fun pcInfo(f: Fields) = PcInfo(
        f.integer("version", 1).let { if (it > Int.MAX_VALUE) throw ProtocolException("The field version is out of its range.") else it.toInt() },
        f.text("app", 1, 32),
        f.text("pc", 1, 64),
        f.integer("port", 1, 65_535).toInt(),
        f.texts("addresses", 1, 4),
    )

    private fun show(f: Fields) = Show(
        f.text("name", 0, 64),
        f.boolean("reads"),
        f.word("from", From.entries),
        f.boolean("approved"),
        // The call's number in ApduStudio's window: it may be 0, and skip numbers (§9.5).
        f.integer("exchange"),
    )

    private fun card(f: Fields): CardMessage {
        val state = f.word("state", CardWord.entries)
        val card = f.integer("card", 1)
        if (state == CardWord.OUT) return CardMessage(state, card)
        // `max_frame` says a storage card, of any technology; an ISO-DEP card is A or B (§6.1).
        val maxFrame = if (f.has("max_frame")) f.integer("max_frame", 1, MAX_FRAME.toLong()).toInt() else null
        val isoDep = maxFrame == null
        val tech = f.word("tech", if (isoDep) listOf(Tech.A, Tech.B) else Tech.entries)
        val uid = if (tech == Tech.F || tech == Tech.V) f.bytes("uid", 8, 8) else f.bytes("uid", 0, 10)
        return CardMessage(
            state = state,
            card = card,
            cause = f.word("cause", Cause.entries),
            tech = tech,
            uid = uid,
            atr = f.bytes("atr", 5, 20),
            historical = if (isoDep && tech == Tech.A) f.bytes("historical", 0, MAX_COMMAND) else null,
            atqa = if (tech == Tech.A) f.bytes("atqa", 2, 2) else null,
            sak = if (tech == Tech.A) f.bytes("sak", 1, 1) else null,
            applicationData = if (tech == Tech.B) f.bytes("application_data", 4, 4) else null,
            protocolInfo = if (tech == Tech.B) f.bytes("protocol_info", 3, MAX_COMMAND) else null,
            pmm = if (tech == Tech.F) f.bytes("pmm", 8, 8) else null,
            systemCode = if (tech == Tech.F) f.bytes("system_code", 2, 2) else null,
            dsfid = if (tech == Tech.V) f.bytes("dsfid", 1, 1) else null,
            responseFlags = if (tech == Tech.V) f.bytes("response_flags", 1, 1) else null,
            limits = Limits(f.integer("max_command", 4, MAX_COMMAND.toLong()).toInt(), f.boolean("extended")),
            maxFrame = maxFrame,
            hiLayerResponse = if (isoDep && tech == Tech.B && f.has("hi_layer_response")) f.bytes("hi_layer_response", 1, Int.MAX_VALUE) else null,
            storageClasses = if (f.has("storage_classes")) f.openWords("storage_classes", 1, 8, StorageClass.entries).ifEmpty { null } else null,
        )
    }

    /** The line of [message], without its line feed. */
    fun write(message: Message): String = Json.write(json(message))

    fun json(message: Message): JsonObject {
        val o = LinkedHashMap<String, JsonValue>()
        o["type"] = JsonString(message.type)
        fun put(key: String, value: Any?) {
            when (value) {
                null -> Unit
                is String -> o[key] = JsonString(value)
                is Int, is Long -> o[key] = JsonNumber(value.toString())
                is Boolean -> o[key] = JsonBoolean(value)
                is Bytes -> o[key] = JsonString(value.toString())
                is Word -> o[key] = JsonString(value.word)
                is List<*> -> o[key] = JsonArray(value.map { if (it is String) JsonString(it) else JsonNumber(it.toString()) })
                is JsonValue -> o[key] = value
                else -> error("no JSON form for $key")
            }
        }
        fun limits(l: Limits?) {
            if (l != null) {
                put("max_command", l.maxCommand)
                put("extended", l.extended)
            }
        }
        when (message) {
            is PairMessage -> {
                put("versions", message.versions)
                put("app", message.app)
                put("device", message.device)
                limits(message.limits)
                put("token", message.token)
            }
            is PhoneHello -> {
                put("versions", message.versions)
                put("app", message.app)
                put("device", message.device)
                limits(message.limits)
            }
            is ReaderMessage -> put("state", message.state)
            is CardMessage -> {
                put("state", message.state)
                put("card", message.card)
                put("cause", message.cause)
                put("tech", message.tech)
                put("uid", message.uid)
                put("atr", message.atr)
                put("historical", message.historical)
                put("atqa", message.atqa)
                put("sak", message.sak)
                put("application_data", message.applicationData)
                put("protocol_info", message.protocolInfo)
                put("pmm", message.pmm)
                put("system_code", message.systemCode)
                put("dsfid", message.dsfid)
                put("response_flags", message.responseFlags)
                put("max_frame", message.maxFrame)
                limits(message.limits)
                put("hi_layer_response", message.hiLayerResponse)
                put("storage_classes", message.storageClasses?.map { it.word })
            }
            is Response -> {
                put("id", message.id)
                put("outcome", message.outcome)
                put("answer", message.answer)
                put("us", message.us)
                put("nfc_timeout", message.nfcTimeout)
            }
            is PcHello -> pcInfo(message.info, ::put)
            is Paired -> pcInfo(message.info, ::put)
            is Command -> {
                put("id", message.id)
                put("card", message.card)
                put("apdu", message.apdu)
                put("timeout", message.timeout)
                if (message.reading) put("reading", true)
                val s = message.show
                put(
                    "show",
                    JsonObject(
                        linkedMapOf(
                            "name" to JsonString(s.name),
                            "reads" to JsonBoolean(s.reads),
                            "from" to JsonString(s.from.word),
                            "approved" to JsonBoolean(s.approved),
                            "exchange" to JsonNumber(s.exchange.toString()),
                        ),
                    ),
                )
            }
            is Cancel -> put("id", message.id)
            is Reset -> {
                put("id", message.id)
                put("card", message.card)
            }
            is Meaning -> {
                put("id", message.id)
                put("text", message.text)
            }
            is Bye -> put("reason", message.reason)
            is ErrorMessage -> {
                put("code", message.code)
                put("text", message.text)
                put("versions", message.versions)
            }
            Pong, Ping -> Unit
        }
        return JsonObject(o)
    }

    private fun pcInfo(info: PcInfo, put: (String, Any?) -> Unit) {
        put("version", info.version)
        put("app", info.app)
        put("pc", info.pc)
        put("port", info.port)
        put("addresses", info.addresses)
    }

    /** A message's fields, checked as they are read; [path] names a nested object's in messages. */
    private class Fields(private val map: Map<String, JsonValue>, private val path: String) {
        fun has(name: String) = name in map

        private fun get(name: String): JsonValue {
            val value = map[name] ?: throw ProtocolException("The field $path$name is missing.")
            if (value == JsonNull) throw ProtocolException("The field $path$name is null.")
            return value
        }

        private fun wrong(name: String, what: String): Nothing = throw ProtocolException("The field $path$name isn't $what.")

        fun text(name: String, min: Int, max: Int): String {
            val s = (get(name) as? JsonString ?: wrong(name, "text")).value
            val n = LinkText.length(s)
            if (n < min || n > max) throw ProtocolException("The field $path$name has $n characters, not $min to $max.")
            return s
        }

        fun integer(name: String, min: Long = 0, max: Long = MAX_INTEGER): Long {
            val v = integerOf(get(name)) ?: wrong(name, "an integer from 0 to 2^53 - 1")
            if (v < min || v > max) throw ProtocolException("The field $path$name is out of its range, $min to $max.")
            return v
        }

        fun boolean(name: String): Boolean = (get(name) as? JsonBoolean ?: wrong(name, "true or false")).value

        fun bytes(name: String, min: Int, max: Int): Bytes {
            val s = (get(name) as? JsonString ?: wrong(name, "bytes")).value
            val b = Bytes.parse(s) ?: wrong(name, "bytes in the link's form")
            if (b.size < min || b.size > max) throw ProtocolException("The field $path$name has ${b.size} bytes, not $min to $max.")
            return b
        }

        fun <W : Word> word(name: String, list: List<W>): W {
            val s = (get(name) as? JsonString ?: wrong(name, "a word")).value
            return list.firstOrNull { it.word == s } ?: throw ProtocolException("The field $path$name holds a word outside its list.")
        }

        /**
         * An array of [min] to [max] open words, none twice (§5.2): the words of [known] it
         * holds, in its order; a word of the right form that isn't in [known] is ignored.
         */
        fun <W : Word> openWords(name: String, min: Int, max: Int, known: List<W>): List<W> {
            val items = (get(name) as? JsonArray ?: wrong(name, "an array")).items
            if (items.size < min || items.size > max) throw ProtocolException("The field $path$name has ${items.size} words, not $min to $max.")
            val words = items.map { item ->
                val s = (item as? JsonString)?.value ?: wrong(name, "an array of words")
                if (s.length !in 1..MAX_OPEN_WORD || !s.all { it in 'a'..'z' || it in '0'..'9' || it == '_' }) {
                    throw ProtocolException("The field $path$name holds a word that isn't 1 to $MAX_OPEN_WORD lower-case letters, digits or _.")
                }
                s
            }
            if (words.toSet().size != words.size) throw ProtocolException("The field $path$name holds a word twice.")
            return words.mapNotNull { s -> known.firstOrNull { it.word == s } }
        }

        fun obj(name: String): Fields = Fields((get(name) as? JsonObject ?: wrong(name, "an object")).fields, "$path$name.")

        fun versions(name: String): List<Int> {
            val items = (get(name) as? JsonArray ?: wrong(name, "an array")).items
            if (items.isEmpty() || items.size > 16) throw ProtocolException("The field $path$name has ${items.size} versions, not 1 to 16.")
            return items.map { item ->
                val v = integerOf(item) ?: wrong(name, "an array of integers")
                if (v < 1 || v > Int.MAX_VALUE) throw ProtocolException("The field $path$name holds a version out of its range.")
                v.toInt()
            }
        }

        fun texts(name: String, min: Int, max: Int): List<String> {
            val items = (get(name) as? JsonArray ?: wrong(name, "an array")).items
            if (items.size < min || items.size > max) throw ProtocolException("The field $path$name has ${items.size} items, not $min to $max.")
            return items.map { (it as? JsonString ?: wrong(name, "an array of texts")).value }
        }

        fun limits(): Limits? {
            val max = has("max_command")
            val ext = has("extended")
            if (max != ext) throw ProtocolException("The fields max_command and extended come together, or not at all.")
            if (!max) return null
            return Limits(integer("max_command", 4, MAX_COMMAND.toLong()).toInt(), boolean("extended"))
        }

        /** An integer as §5.2 writes it: decimal digits only, from 0 to 2^53 - 1; else null. */
        private fun integerOf(value: JsonValue): Long? {
            val t = (value as? JsonNumber)?.text ?: return null
            if (t.isEmpty() || t.length > 16 || !t.all { it in '0'..'9' }) return null
            if (t.length > 1 && t[0] == '0') return null
            return t.toLong().takeIf { it <= MAX_INTEGER }
        }
    }
}
