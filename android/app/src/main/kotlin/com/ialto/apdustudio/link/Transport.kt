// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

/** Why a connection to the PC failed or ended, as the phone acts on it (phone-link.md §3, §4). */
sealed class LinkFailure(message: String) : Exception(message) {
    /** No address of the PC answered, or the network failed before the PC proved its key. */
    class Unreachable(message: String) : LinkFailure(message)

    /** The PC at [address] presented another key than the one pinned: the phone sent it nothing (§3.4). */
    class OtherKey(val address: String) : LinkFailure("The PC at $address presented another key than the one pinned.")

    /**
     * The PC, whose key the phone checked, refused the phone with TLS's `access_denied`, during
     * the handshake or before its first message (§3.4).
     */
    class Refused : LinkFailure("The PC refused this phone's key.")

    /** The connection ended: closed by the PC, the network or this phone. */
    class Ended(message: String) : LinkFailure(message)

    /** The Android Keystore couldn't make or give the phone's key: nothing was sent. */
    class NoKey(message: String) : LinkFailure(message)
}

/** A connection to the PC whose key the phone checked, carrying the link's messages. */
interface Connection {
    /** The PC's address that answered, tried first the next time. */
    val address: String

    /**
     * The PC's next message. Throws [LinkFailure.Ended] when the connection ends,
     * [LinkFailure.Refused] when the PC refused the phone before its first message, and
     * [ProtocolException] for a line that isn't a message of the PC. Cancelling it closes the
     * connection.
     */
    suspend fun receive(): Message

    /** Sends [message], whole; throws [LinkFailure.Ended] if the connection ended. */
    suspend fun send(message: Message)

    /** Sends TLS's `close_notify`, then closes the connection; any call waiting on it ends. */
    fun close()
}

/** What connects the phone to a PC: TLS 1.3 over TCP, or a fake in the tests. */
interface Transport {
    /** The fingerprint of the phone's key, which each connection presents; throws [LinkFailure.NoKey]. */
    suspend fun fingerprint(): Bytes

    /**
     * Connects to the PC at the first of [addresses] that completes a TLS handshake in which the
     * PC proves the key [pin]. Throws [LinkFailure.OtherKey] when a PC answered with another key
     * and none with [pin], and [LinkFailure.Unreachable] otherwise: never [LinkFailure.Refused].
     * A genuine PC refuses only once the handshake proved its key, at the first read; an alert
     * in the handshake may come from anyone holding the PC's certificate (§3.4).
     */
    suspend fun connect(addresses: List<String>, port: Int, pin: Bytes): Connection
}

/** Telling the PC's refusal from other failures (§3.4). */
object Refusals {
    /**
     * Whether [error] reports TLS's `access_denied` alert, received from the PC. Android's TLS
     * (BoringSSL, through Conscrypt) names it `TLSV1_ALERT_ACCESS_DENIED` in the exception's
     * message; the JVM's, "Received fatal alert: access_denied".
     */
    fun accessDenied(error: Throwable): Boolean = generateSequence(error) { it.cause }.take(8).any { e ->
        val message = e.message ?: return@any false
        message.contains("ALERT_ACCESS_DENIED", ignoreCase = true) || message.contains("alert: access_denied", ignoreCase = true)
    }
}
