// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import java.net.InetAddress

/**
 * The PC's address as a pairing code gives it, checked before anything connects to it: an IPv4
 * address written out, on the local network. A code seen on a web page or in a message then
 * can't link the phone to a server on the internet, and no name is looked up: the text is read
 * here, digit by digit, never by `InetAddress.getByName`, which on Android asks a DNS server for
 * any text it can't read as an address. Protocol v1 links over IPv4 only; an IPv4 address
 * mapped in IPv6 (`::ffff:a.b.c.d`) is judged by its IPv4 address (phone-link.md §3.2).
 */
object PcAddress {
    sealed interface Checked {
        data class Local(val address: InetAddress) : Checked

        /** Refused, with words for the person. */
        data class Refused(val why: String) : Checked
    }

    /** Judges an address the code or the PC gave; a refusal quotes it cleaned and cut (§5.2). */
    fun check(text: String): Checked {
        val shown = LinkText.cut(LinkText.shown(text), SHOWN)
        mapped(text)?.let { v4 ->
            val checked = check(v4)
            return if (checked is Checked.Refused) Checked.Refused("$shown isn’t on a local network: the phone links only to a PC on the same network.") else checked
        }
        if (looksLikeIpv6(text)) {
            return Checked.Refused("$shown is an IPv6 address: this version links only over IPv4, to a PC on the same network.")
        }
        val bytes = parse(text) ?: return Checked.Refused("“$shown” isn’t an IP address: the code must give the PC’s address, not a name.")
        return if (isLocal(bytes)) {
            Checked.Local(InetAddress.getByAddress(bytes))
        } else {
            Checked.Refused("$shown isn’t on a local network: the phone links only to a PC on the same network.")
        }
    }

    /** The most of an address a refusal quotes: an IPv6 address's length, and some. */
    private const val SHOWN = 45

    /**
     * Private (10/8, 172.16/12, 192.168/16, RFC 1918) or link-local (169.254/16, RFC 3927).
     * Loopback isn't: on the phone it is the phone.
     */
    fun isLocal(address: ByteArray): Boolean {
        if (address.size != 4) return false
        val b = address.map { it.toInt() and 0xFF }
        return b[0] == 10 ||
            (b[0] == 172 && b[1] in 16..31) ||
            (b[0] == 192 && b[1] == 168) ||
            (b[0] == 169 && b[1] == 254)
    }

    /**
     * The 4 bytes of an IPv4 address written as four decimal numbers of 0 to 255, or null.
     * Leading zeros are refused: some read them as octal.
     */
    fun parse(text: String): ByteArray? {
        val parts = text.split('.')
        if (parts.size != 4) return null
        val bytes = ByteArray(4)
        for ((i, part) in parts.withIndex()) {
            if (part.isEmpty() || part.length > 3 || !part.all { it in '0'..'9' }) return null
            if (part.length > 1 && part[0] == '0') return null
            val value = part.toInt()
            if (value > 255) return null
            bytes[i] = value.toByte()
        }
        return bytes
    }

    /** Whether [text], an IPv4 address or one mapped in IPv6, is local (§3.2, the vectors `local_address`). */
    fun isLocal(text: String): Boolean = check(text) is Checked.Local

    /** The IPv4 address of an IPv4-mapped IPv6 address (`::ffff:a.b.c.d`), judged by it (§3.2). */
    private fun mapped(text: String): String? {
        val lower = text.lowercase()
        for (prefix in listOf("::ffff:", "0:0:0:0:0:ffff:")) {
            if (lower.startsWith(prefix) && parse(text.substring(prefix.length)) != null) return text.substring(prefix.length)
        }
        return null
    }

    /** Hex digits and at least two colons (`::` or groups), with dots for an IPv4 tail: only to say why it is refused. */
    private fun looksLikeIpv6(text: String) =
        text.count { it == ':' } >= 2 && text.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' || it == ':' || it == '.' }
}
