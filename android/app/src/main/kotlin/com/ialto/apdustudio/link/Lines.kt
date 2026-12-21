// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream

/**
 * The link's lines (phone-link.md §5.1): one message per line, ended by a line feed, 262,144
 * bytes at most with it. A longer line is a protocol error as soon as the limit is passed: the
 * reader never keeps more of it.
 */
class LineReader(private val input: InputStream, private val max: Int = Codec.MAX_LINE) {
    private val buffer = ByteArray(8192)
    private var start = 0
    private var end = 0

    /**
     * The next line, without its line feed; null when the connection ended between lines. A
     * connection that ends inside a line ended: [EOFException], not a protocol error.
     */
    fun next(): ByteArray? {
        val line = java.io.ByteArrayOutputStream()
        while (true) {
            if (start == end) {
                val n = input.read(buffer)
                if (n < 0) {
                    if (line.size() > 0) throw EOFException("The connection ended inside a line.")
                    return null
                }
                start = 0
                end = n
            }
            var i = start
            while (i < end && buffer[i] != NEWLINE) i++
            val count = i - start
            // The line feed counts in the limit.
            if (line.size() + count + (if (i < end) 1 else 0) > max) throw ProtocolException("A line longer than $max bytes.")
            line.write(buffer, start, count)
            if (i < end) {
                start = i + 1
                val bytes = line.toByteArray()
                if (bytes.isEmpty()) throw ProtocolException("An empty line.")
                return bytes
            }
            start = end
        }
    }

    private companion object {
        const val NEWLINE: Byte = 0x0A
    }
}

/** Writes each message whole, with its line feed, and flushes it at once. */
class LineWriter(private val output: OutputStream) {
    @Synchronized
    fun send(message: Message) {
        val bytes = (Codec.write(message) + "\n").toByteArray(Charsets.UTF_8)
        check(bytes.size <= Codec.MAX_LINE) { "a message longer than a line" }
        output.write(bytes)
        output.flush()
    }
}
