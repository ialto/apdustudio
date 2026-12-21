// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import android.annotation.SuppressLint
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509ExtendedTrustManager
import kotlin.coroutines.EmptyCoroutineContext

/**
 * TLS 1.3 to the PC (phone-link.md §3.1, §3.3, §3.4): the phone is the client, presents its own
 * key, and accepts only the PC whose key it pinned, whatever its certificate's names and dates.
 * No session is kept to resume: each connection has its own context, so each handshake is full.
 */
class TlsTransport(
    private val identity: () -> PhoneIdentity,
    /** The address to connect to for a PC's address, or null for one off the local network. */
    private val local: (String) -> InetAddress? = { (PcAddress.check(it) as? PcAddress.Checked.Local)?.address },
    /**
     * Where the sockets block, and where they close. It must run a second task while one is
     * blocked in a socket: closing is what ends a blocked read. Dispatchers.IO does; a dispatcher
     * of one thread (limitedParallelism(1)) would never run the close, and a cancel would hang.
     */
    private val io: CoroutineDispatcher = Dispatchers.IO,
    /** To connect to one address, then for the whole handshake (§3.1, the PC's own limit). */
    private val stepMs: Long = 5_000,
) : Transport {
    override suspend fun fingerprint(): Bytes = withContext(io) { key().fingerprint }

    /** The phone's identity, from the Android Keystore, which can fail. */
    private fun key(): PhoneIdentity = try {
        identity()
    } catch (e: Exception) {
        throw LinkFailure.NoKey("The Android Keystore failed: ${e.javaClass.simpleName}.")
    }

    override suspend fun connect(addresses: List<String>, port: Int, pin: Bytes): Connection = withContext(io) {
        // The phone's key first: a Keystore that fails sends nothing at all, not even a TCP SYN.
        val mine = key()
        var otherKey: LinkFailure.OtherKey? = null
        var last: LinkFailure? = null
        for (address in addresses) {
            // Never a connection off the local network, whatever the PC said (§3.1).
            val ip = local(address) ?: continue
            try {
                return@withContext open(ip, address, port, pin, mine)
            } catch (e: LinkFailure.OtherKey) {
                otherKey = e
            } catch (e: LinkFailure.Unreachable) {
                last = e
            }
        }
        throw otherKey ?: last ?: LinkFailure.Unreachable("None of the PC's addresses is on the local network.")
    }

    /**
     * One address: the connection, then the handshake, each within [stepMs], whatever the PC
     * drips; cancelled, the socket is closed at once, so Stop and a new scan don't wait.
     */
    private suspend fun open(ip: InetAddress, address: String, port: Int, pin: Bytes, mine: PhoneIdentity): Connection {
        val plain = Socket()
        val connected = try {
            withTimeoutOrNull(stepMs) {
                closing(plain, io) {
                    plain.tcpNoDelay = true
                    plain.connect(InetSocketAddress(ip, port), stepMs.toInt())
                }
            }
        } catch (e: IOException) {
            null
        }
        if (connected == null) {
            closeQuietly(plain)
            throw LinkFailure.Unreachable("No connection to $address, port $port.")
        }
        val trust = PinningTrustManager(pin)
        val ssl = try {
            val context = SSLContext.getInstance("TLSv1.3")
            context.init(arrayOf(IdentityKeyManager(mine)), arrayOf(trust), null)
            (context.socketFactory.createSocket(plain, address, port, true) as SSLSocket).apply {
                useClientMode = true
                enabledProtocols = arrayOf("TLSv1.3")
            }
        } catch (e: Exception) {
            closeQuietly(plain)
            throw LinkFailure.Unreachable("This phone's TLS couldn't start: ${e.javaClass.simpleName}.")
        }
        val shaken = try {
            withTimeoutOrNull(stepMs) { closing(ssl, io) { ssl.startHandshake() } }
        } catch (e: IOException) {
            null
        }
        if (shaken == null) {
            closeQuietly(ssl)
            // An access_denied here isn't the PC's refusal: a genuine PC judges the phone's key
            // after the phone's last flight, so its refusal comes at the first read. During the
            // handshake, before CertificateVerify proved the key, anyone holding the PC's
            // certificate can send one (§3.4): the phone keeps its PC.
            throw if (trust.mismatch) LinkFailure.OtherKey(address) else LinkFailure.Unreachable("The TLS handshake with $address failed.")
        }
        return TlsConnection(ssl, address, io)
    }

    private class TlsConnection(private val ssl: SSLSocket, override val address: String, private val io: CoroutineDispatcher) : Connection {
        private val lines = LineReader(ssl.inputStream)
        private val writer = LineWriter(ssl.outputStream)

        @Volatile
        private var heard = false

        override suspend fun receive(): Message = closing(ssl, io) { read() }

        private fun read(): Message {
            val line = try {
                lines.next()
            } catch (e: IOException) {
                // TLS 1.3 ends the client's handshake before the PC has judged its key: the
                // PC's refusal comes at the first read (§3.4).
                if (!heard && Refusals.accessDenied(e)) throw LinkFailure.Refused()
                throw LinkFailure.Ended("The connection to the PC ended.")
            } ?: throw LinkFailure.Ended("The PC closed the connection.")
            heard = true
            return Codec.parse(line, End.PC)
        }

        override suspend fun send(message: Message) = closing(ssl, io) {
            try {
                writer.send(message)
            } catch (e: IOException) {
                throw LinkFailure.Ended("The connection to the PC ended.")
            }
        }

        override fun close() = closeAway(ssl, io)
    }

    /**
     * Accepts only the PC whose key is [pin]: no chain, no authority, no names, no dates (§3.4).
     * Android's own trust manager would ask for an authority; the pin is stricter.
     */
    @SuppressLint("CustomX509TrustManager")
    private class PinningTrustManager(private val pin: Bytes) : X509ExtendedTrustManager() {
        @Volatile
        var mismatch = false

        private fun check(chain: Array<out X509Certificate>?) {
            val first = chain?.firstOrNull() ?: throw CertificateException("The PC presented no certificate.")
            if (Fingerprints.of(first.publicKey.encoded) != pin) {
                mismatch = true
                throw CertificateException("The PC's key isn't the one pinned.")
            }
        }

        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) = check(chain)
        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) = check(chain)
        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) = check(chain)

        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = refuse()
        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) = refuse()
        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) = refuse()

        private fun refuse(): Nothing = throw CertificateException("The phone is never the server.")

        override fun getAcceptedIssuers(): Array<X509Certificate> = arrayOf()
    }

    private companion object {
        /**
         * Runs [work], which blocks in [socket], so that cancelling the caller closes the socket
         * and ends it. Its failure comes back as a value: once cancelled, the caller ends as
         * cancelled, not with the failure the closing brings.
         */
        suspend fun <T> closing(socket: Socket, io: CoroutineDispatcher, work: () -> T): T = coroutineScope {
            val running = async(io) { runCatching(work) }
            val result = try {
                running.await()
            } catch (e: CancellationException) {
                closeAway(socket, io)
                throw e
            }
            result.getOrThrow()
        }

        /**
         * Closes [socket] on [io], not on the caller's thread: closing a TLS socket writes its
         * close_notify, and Android refuses a write on the main thread, where the link runs
         * (NetworkOnMainThreadException, seen on a Pixel 6). A blocked read ends as it closes.
         */
        fun closeAway(socket: Socket, io: CoroutineDispatcher) {
            io.dispatch(EmptyCoroutineContext, Runnable { closeQuietly(socket) })
        }

        /** Closes [socket]; on [io], no exception may escape, or it would end the process. */
        fun closeQuietly(socket: Socket) {
            try {
                socket.close()
            } catch (e: Exception) {
                // Closed already, or the connection is gone: nothing more to end.
            }
        }
    }
}
