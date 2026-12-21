// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets

/** A JSON value (RFC 8259), as the link's strict reading gives it (phone-link.md §5.1). */
sealed interface JsonValue

/** An object: its fields in the order they came, each key once. */
data class JsonObject(val fields: Map<String, JsonValue>) : JsonValue

data class JsonArray(val items: List<JsonValue>) : JsonValue

data class JsonString(val value: String) : JsonValue

/** A number as written: the link's integers are checked by their text, never through a double. */
data class JsonNumber(val text: String) : JsonValue

data class JsonBoolean(val value: Boolean) : JsonValue

data object JsonNull : JsonValue

/**
 * A line that isn't a message of the link: what the end that finds it says in `error` `protocol`
 * (§5.1). Its words name what was wrong, never the values: a line may hold a token or an APDU.
 */
class ProtocolException(message: String) : Exception(message)

/**
 * JSON read strictly, as §5.1 and §5.2 ask: UTF-8 only, no key twice in an object at any depth,
 * no lone surrogate, no carriage return, 16 levels at most. Android's `org.json` takes all of
 * these, and reads numbers through doubles.
 */
object Json {
    const val MAX_DEPTH = 16

    /** The text of a line's bytes, which must be UTF-8. */
    fun utf8(bytes: ByteArray): String = try {
        StandardCharsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (e: CharacterCodingException) {
        throw ProtocolException("The line isn't UTF-8.")
    }

    fun parse(text: String): JsonValue = Reader(text).document()

    /** JSON as the link writes it: no spaces, the fields in their order, UTF-8 left as it is. */
    fun write(value: JsonValue): String = StringBuilder().also { write(it, value) }.toString()

    private fun write(out: StringBuilder, value: JsonValue) {
        when (value) {
            is JsonObject -> {
                out.append('{')
                var first = true
                for ((key, item) in value.fields) {
                    if (!first) out.append(',')
                    first = false
                    string(out, key)
                    out.append(':')
                    write(out, item)
                }
                out.append('}')
            }
            is JsonArray -> {
                out.append('[')
                value.items.forEachIndexed { i, item ->
                    if (i > 0) out.append(',')
                    write(out, item)
                }
                out.append(']')
            }
            is JsonString -> string(out, value.value)
            is JsonNumber -> out.append(value.text)
            is JsonBoolean -> out.append(value.value)
            JsonNull -> out.append("null")
        }
    }

    private fun string(out: StringBuilder, s: String) {
        out.append('"')
        var i = 0
        while (i < s.length) {
            val c = s[i]
            when {
                c == '"' -> out.append("\\\"")
                c == '\\' -> out.append("\\\\")
                c == '\n' -> out.append("\\n")
                c == '\r' -> out.append("\\r")
                c == '\t' -> out.append("\\t")
                c < ' ' || c == '\u2028' || c == '\u2029' -> out.append("\\u").append(c.code.toString(16).uppercase().padStart(4, '0'))
                // A lone surrogate isn't text: written as the replacement character.
                Character.isHighSurrogate(c) && i + 1 < s.length && Character.isLowSurrogate(s[i + 1]) -> {
                    out.append(c).append(s[i + 1])
                    i++
                }
                Character.isSurrogate(c) -> out.append('\uFFFD')
                else -> out.append(c)
            }
            i++
        }
        out.append('"')
    }

    private class Reader(private val s: String) {
        private var i = 0

        fun document(): JsonValue {
            val value = value(1)
            space()
            if (i < s.length) fail("Something follows the JSON value.")
            return value
        }

        private fun fail(why: String): Nothing = throw ProtocolException(why)

        private fun space() {
            while (i < s.length) {
                when (s[i]) {
                    ' ', '\t' -> i++
                    '\r' -> fail("A carriage return.")
                    '\n' -> fail("A line feed inside the line.")
                    else -> return
                }
            }
        }

        private fun value(depth: Int): JsonValue {
            space()
            if (i >= s.length) fail("The JSON ends too soon.")
            return when (s[i]) {
                '{' -> obj(depth)
                '[' -> array(depth)
                '"' -> JsonString(string())
                't' -> literal("true", JsonBoolean(true))
                'f' -> literal("false", JsonBoolean(false))
                'n' -> literal("null", JsonNull)
                else -> number()
            }
        }

        private fun literal(word: String, value: JsonValue): JsonValue {
            if (!s.startsWith(word, i)) fail("Not JSON.")
            i += word.length
            return value
        }

        private fun obj(depth: Int): JsonObject {
            if (depth > MAX_DEPTH) fail("Values nested more than $MAX_DEPTH deep.")
            i++
            val fields = LinkedHashMap<String, JsonValue>()
            space()
            if (i < s.length && s[i] == '}') {
                i++
                return JsonObject(fields)
            }
            while (true) {
                space()
                if (i >= s.length || s[i] != '"') fail("An object's key isn't a string.")
                val key = string()
                space()
                if (i >= s.length || s[i] != ':') fail("No colon after a key.")
                i++
                val item = value(depth + 1)
                if (fields.put(key, item) != null) fail("A key is written twice in one object.")
                space()
                if (i >= s.length) fail("The JSON ends too soon.")
                when (s[i++]) {
                    ',' -> continue
                    '}' -> return JsonObject(fields)
                    else -> fail("No comma or brace after an object's field.")
                }
            }
        }

        private fun array(depth: Int): JsonArray {
            if (depth > MAX_DEPTH) fail("Values nested more than $MAX_DEPTH deep.")
            i++
            val items = ArrayList<JsonValue>()
            space()
            if (i < s.length && s[i] == ']') {
                i++
                return JsonArray(items)
            }
            while (true) {
                items += value(depth + 1)
                space()
                if (i >= s.length) fail("The JSON ends too soon.")
                when (s[i++]) {
                    ',' -> continue
                    ']' -> return JsonArray(items)
                    else -> fail("No comma or bracket after an array's item.")
                }
            }
        }

        private fun string(): String {
            i++ // the quote
            val out = StringBuilder()
            while (true) {
                if (i >= s.length) fail("A string isn't closed.")
                val c = s[i++]
                when {
                    c == '"' -> return out.toString()
                    c == '\\' -> escape(out)
                    c < ' ' -> fail("A control character inside a string.")
                    else -> out.append(c)
                }
            }
        }

        private fun escape(out: StringBuilder) {
            if (i >= s.length) fail("A string isn't closed.")
            when (val c = s[i++]) {
                '"', '\\', '/' -> out.append(c)
                'b' -> out.append('\b')
                'f' -> out.append('\u000C')
                'n' -> out.append('\n')
                'r' -> out.append('\r')
                't' -> out.append('\t')
                'u' -> {
                    val unit = hex4()
                    when {
                        Character.isHighSurrogate(unit) -> {
                            if (!s.startsWith("\\u", i)) fail("A lone surrogate.")
                            i += 2
                            val low = hex4()
                            if (!Character.isLowSurrogate(low)) fail("A lone surrogate.")
                            out.append(unit).append(low)
                        }
                        Character.isLowSurrogate(unit) -> fail("A lone surrogate.")
                        else -> out.append(unit)
                    }
                }
                else -> fail("An unknown escape in a string.")
            }
        }

        private fun hex4(): Char {
            if (i + 4 > s.length) fail("A \\u escape too short.")
            var v = 0
            repeat(4) {
                // ASCII only: Character.digit would take other scripts' digits and fullwidth letters.
                val d = when (val c = s[i++]) {
                    in '0'..'9' -> c - '0'
                    in 'A'..'F' -> c - 'A' + 10
                    in 'a'..'f' -> c - 'a' + 10
                    else -> -1
                }
                if (d < 0) fail("A \\u escape that isn't hex.")
                v = (v shl 4) or d
            }
            return v.toChar()
        }

        /** RFC 8259's number: `-`, then `0` or digits not starting with 0, a fraction, an exponent. */
        private fun number(): JsonNumber {
            val start = i
            if (i < s.length && s[i] == '-') i++
            when {
                i < s.length && s[i] == '0' -> i++
                i < s.length && s[i] in '1'..'9' -> while (i < s.length && s[i] in '0'..'9') i++
                else -> fail("Not JSON.")
            }
            if (i < s.length && s[i] == '.') {
                i++
                if (i >= s.length || s[i] !in '0'..'9') fail("Not JSON.")
                while (i < s.length && s[i] in '0'..'9') i++
            }
            if (i < s.length && (s[i] == 'e' || s[i] == 'E')) {
                i++
                if (i < s.length && (s[i] == '+' || s[i] == '-')) i++
                if (i >= s.length || s[i] !in '0'..'9') fail("Not JSON.")
                while (i < s.length && s[i] in '0'..'9') i++
            }
            return JsonNumber(s.substring(start, i))
        }
    }
}
