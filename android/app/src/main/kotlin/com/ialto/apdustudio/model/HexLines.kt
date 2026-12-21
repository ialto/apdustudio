// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import java.util.Locale

/** Bytes set out in lines for reading, each with its offset when there are several. */
object HexLines {
    /** A line: its offset in hex (blank for the status word alone), its bytes, the status word ending it. */
    data class Line(val offset: String?, val bytes: String, val sw: String? = null)

    /**
     * [bytes] ("00", "A4"…), [perLine] a line; [sw] ends the last line when there is room for it,
     * else has a line of its own. Offsets count from 0: 2 hex digits up to 256 bytes, 4 past that.
     */
    fun of(bytes: List<String>, perLine: Int, sw: String? = null, offsets: Boolean = false): List<Line> {
        require(perLine >= 1)
        val chunks = bytes.chunked(perLine)
        val several = chunks.size > 1 || offsets
        val digits = if (bytes.size > 256) 4 else 2
        val lines = chunks.mapIndexed { k, chunk ->
            Line(if (several) String.format(Locale.ROOT, "%0${digits}X", k * perLine) else null, chunk.joinToString(" "))
        }.toMutableList()
        if (sw.isNullOrEmpty()) return lines
        val last = chunks.lastOrNull()
        when {
            last == null -> lines += Line(null, "", sw)
            last.size + 2 <= perLine -> lines[lines.lastIndex] = lines.last().copy(sw = sw)
            else -> lines += Line(if (several) " ".repeat(digits) else null, "", sw)
        }
        return lines
    }

    /**
     * Whether [count] bytes, and a status word after them when [sw], hold on one line of [chars]
     * characters after a 2-character arrow: such a line needs no offset.
     */
    fun fits(chars: Int, count: Int, sw: Boolean = false): Boolean = 2 + 3 * (count + if (sw) 2 else 0) - 1 <= chars

    /** The most bytes a line holds in [chars] characters, after a 2-character arrow and the offset. */
    fun perLine(chars: Int, count: Int): Int {
        val offset = (if (count > 256) 4 else 2) + 2
        return listOf(16, 8, 4, 2).firstOrNull { 2 + offset + 3 * it - 1 <= chars } ?: 1
    }
}
