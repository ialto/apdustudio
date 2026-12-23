// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import java.security.MessageDigest

/** A pairing code as the phone reads it from the QR code ApduStudio shows (phone-link.md §4.1). */
data class PairingCode(val port: Int, val token: Bytes, val fingerprint: Bytes, val addresses: List<String>) {
    /** What reading a QR code gives, in §4.1's order of judging. */
    sealed interface Read {
        data class Ok(val code: PairingCode) : Read

        /** Not an ApduStudio pairing code, or one that doesn't follow its format. */
        data object NotACode : Read

        /** A code of a newer format: the app must be updated. */
        data object Newer : Read

        /** A code that gives an address outside the local network. */
        data object NotLocal : Read
    }

    companion object {
        const val PREFIX = "APDUSTUDIO-PAIR:"
        const val FORMAT = 1
        const val MAX_ADDRESSES = 4

        fun read(text: String): Read {
            // Any case: QR's alphanumeric mode holds upper case, a reader may give lower.
            val upper = buildString(text.length) { text.forEach { append(if (it in 'a'..'z') it - 32 else it) } }
            if (!upper.startsWith(PREFIX)) return Read.NotACode
            val fields = upper.substring(PREFIX.length).split(':')
            val format = fields[0]
            if (!decimal(format) || format == "0") return Read.NotACode
            if (format != FORMAT.toString()) return Read.Newer
            if (fields.size != 5) return Read.NotACode
            val port = fields[1].takeIf { decimal(it) && it.length <= 5 }?.toInt()?.takeIf { it in 1..65_535 } ?: return Read.NotACode
            val token = hex(fields[2], 16) ?: return Read.NotACode
            val fingerprint = hex(fields[3], 32) ?: return Read.NotACode
            val addresses = fields[4].split('+')
            if (addresses.size > MAX_ADDRESSES) return Read.NotACode
            val parsed = addresses.map { PcAddress.parse(it) ?: return Read.NotACode }
            if (!parsed.all { PcAddress.isLocal(it) }) return Read.NotLocal
            return Read.Ok(PairingCode(port, token, fingerprint, addresses))
        }

        /** Decimal digits with no leading zero. */
        private fun decimal(s: String) = s.isNotEmpty() && s.all { it in '0'..'9' } && (s.length == 1 || s[0] != '0')

        /** [size] bytes as 2 × size hex digits, no spaces. */
        private fun hex(s: String, size: Int): Bytes? {
            if (s.length != 2 * size || !s.all { it in '0'..'9' || it in 'A'..'F' }) return null
            return Bytes(ByteArray(size) { ((Character.digit(s[2 * it], 16) shl 4) or Character.digit(s[2 * it + 1], 16)).toByte() })
        }
    }
}

/** Keys and the value the person compares (§3.4). */
object Fingerprints {
    /** A certificate's fingerprint: the SHA-256 of its SubjectPublicKeyInfo, `PublicKey.getEncoded()`. */
    fun of(subjectPublicKeyInfo: ByteArray): Bytes = Bytes(sha256(subjectPublicKeyInfo))

    /** The 80 bytes a pairing's comparison value is drawn from: the token, the PC's, the phone's. */
    fun hashed(token: Bytes, pc: Bytes, phone: Bytes): ByteArray {
        require(token.size == 16 && pc.size == 32 && phone.size == 32) { "a token of 16 bytes and two fingerprints of 32" }
        return token.toByteArray() + pc.toByteArray() + phone.toByteArray()
    }

    /** The comparison value: the first 8 bytes of the SHA-256 of [hashed], in four groups of four hex digits. */
    fun comparison(token: Bytes, pc: Bytes, phone: Bytes): String {
        val digits = Bytes(sha256(hashed(token, pc, phone)).copyOf(8)).toString().replace(" ", "")
        return digits.chunked(4).joinToString(" ")
    }

    /** The comparison value in its groups, as the faceplate shows them, two to a line. */
    fun groups(value: String): List<String> = value.split(' ').chunked(2).map { it.joinToString(" ") }

    private fun sha256(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes)
}

/** The protocol's versions (§7). */
object Versions {
    /** The versions this app speaks. */
    val SPOKEN = listOf(2)

    sealed interface Choice {
        data class Chosen(val version: Int) : Choice

        /** No version in common: [end] must be updated, the one whose highest version is the lower. */
        data class Update(val end: End) : Choice
    }

    fun choose(phone: List<Int>, pc: List<Int>): Choice {
        val common = phone.intersect(pc.toSet())
        if (common.isNotEmpty()) return Choice.Chosen(common.max())
        return Choice.Update(if (phone.max() < pc.max()) End.PHONE else End.PC)
    }
}
