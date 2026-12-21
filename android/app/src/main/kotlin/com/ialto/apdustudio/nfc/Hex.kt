// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

/** Bytes as ApduStudio writes them: two upper-case hex digits each, spaced. */
object Hex {
    private const val DIGITS = "0123456789ABCDEF"

    fun format(bytes: ByteArray, from: Int = 0, to: Int = bytes.size): String {
        val out = StringBuilder((to - from) * 3)
        for (i in from until to) {
            if (i > from) out.append(' ')
            val b = bytes[i].toInt() and 0xFF
            out.append(DIGITS[b shr 4]).append(DIGITS[b and 0x0F])
        }
        return out.toString()
    }

    /** Reads hex digits, spaces ignored; throws [IllegalArgumentException] on anything else. */
    fun parse(text: String): ByteArray {
        val digits = text.filterNot { it.isWhitespace() }
        // The text stays out of the messages: an uncaught exception's message reaches Android's log.
        require(digits.length % 2 == 0) { "An odd number of hex digits (${digits.length})." }
        return ByteArray(digits.length / 2) { i ->
            val hi = Character.digit(digits[2 * i], 16)
            val lo = Character.digit(digits[2 * i + 1], 16)
            require(hi >= 0 && lo >= 0) { "Not a hex digit, at byte ${i + 1}." }
            ((hi shl 4) or lo).toByte()
        }
    }
}

/** The status word at the end of an answer, or null when the answer has fewer than two bytes. */
fun ByteArray.statusWord(): Int? =
    if (size < 2) null else ((this[size - 2].toInt() and 0xFF) shl 8) or (this[size - 1].toInt() and 0xFF)
