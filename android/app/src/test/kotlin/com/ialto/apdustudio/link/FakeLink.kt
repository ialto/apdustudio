// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import java.io.File
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate

/** The files of `tests/phone-link`, which Gradle names. */
object PhoneLinkFiles {
    val folder = File(System.getProperty("apdustudio.phoneLink") ?: error("run by Gradle, which names the folder"))

    fun certificate(name: String): X509Certificate =
        folder.resolve(name).inputStream().use { CertificateFactory.getInstance("X.509").generateCertificate(it) as X509Certificate }

    fun fingerprint(name: String): Bytes = Fingerprints.of(certificate(name).publicKey.encoded)
}

/** A connection whose PC the test plays. */
class FakeConnection(override val address: String = "192.168.1.20") : Connection {
    private val incoming = Channel<Any>(Channel.UNLIMITED)
    private val outgoing = Channel<Message>(Channel.UNLIMITED)

    @Volatile
    var closed = false
        private set

    /** The PC sends [message]. */
    fun pc(message: Message) {
        incoming.trySend(message)
    }

    /** The connection fails as [failure] says, at the phone's next read. */
    fun fail(failure: Throwable) {
        incoming.trySend(failure)
    }

    /** What the phone sent, in order, since the last call. */
    fun sent(): List<Message> = generateSequence { outgoing.tryReceive().getOrNull() }.toList()

    override suspend fun receive(): Message {
        if (closed) throw LinkFailure.Ended("closed")
        val next = incoming.receive()
        if (next is Throwable) throw next
        return next as Message
    }

    override suspend fun send(message: Message) {
        if (closed) throw LinkFailure.Ended("closed")
        outgoing.trySend(message)
    }

    override fun close() {
        closed = true
        incoming.trySend(LinkFailure.Ended("closed"))
    }
}

/** A transport whose connections the test gives, one per call, or failures. */
class FakeTransport(private val mine: Bytes) : Transport {
    data class Call(val addresses: List<String>, val port: Int, val pin: Bytes)

    val calls = mutableListOf<Call>()
    private val next = ArrayDeque<() -> Connection>()

    /** The next call connects, to [connection]. */
    fun connects(connection: FakeConnection = FakeConnection()): FakeConnection {
        next.addLast { connection }
        return connection
    }

    /** The next call fails with [failure]. */
    fun fails(failure: LinkFailure) {
        next.addLast { throw failure }
    }

    /** The phone's Keystore fails. */
    var noKey = false

    override suspend fun fingerprint() = if (noKey) throw LinkFailure.NoKey("broken") else mine

    override suspend fun connect(addresses: List<String>, port: Int, pin: Bytes): Connection {
        if (noKey) throw LinkFailure.NoKey("broken")
        calls += Call(addresses, port, pin)
        val step = next.removeFirstOrNull() ?: throw LinkFailure.Unreachable("no PC")
        return step()
    }
}

/** The local network permission: granted, or asked and answered by the test. */
class FakeLocalNetwork(var granted: Boolean = true) : LocalNetwork {
    var asked = 0
    private var answer: CompletableDeferred<Boolean>? = null

    /** The person answers the question on screen. */
    fun answer(allow: Boolean) {
        granted = allow
        answer!!.complete(allow)
    }

    override suspend fun allowed(ask: Boolean): Boolean {
        if (granted || !ask) return granted
        asked++
        return CompletableDeferred<Boolean>().also { answer = it }.await()
    }
}
