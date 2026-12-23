// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.AfterClass
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.file.Files
import java.security.KeyStore
import java.security.KeyStoreException
import java.security.PrivateKey
import java.security.cert.X509Certificate
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.TimeUnit
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLServerSocket
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509ExtendedTrustManager
import kotlin.concurrent.thread
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext

/**
 * The phone's TLS (phone-link.md §3.3, §3.4) against a PC played by the JVM's TLS, with keys made
 * at test time. Android's TLS differs from the JVM's: what only a phone shows is measured on a
 * phone.
 */
class TlsTest {
    /** A PC that listens on the loopback, which the phone never reaches outside the tests. */
    private class Pc(private val key: KeyStore, protocols: Array<String> = arrayOf("TLSv1.3")) : AutoCloseable {
        val socket: SSLServerSocket
        val phoneKey = CompletableFuture<Bytes>()

        init {
            val trust = object : X509ExtendedTrustManager() {
                override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = record(chain)
                override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) = record(chain)
                override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) = record(chain)
                override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) = Unit
                override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, socket: Socket?) = Unit
                override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?, engine: SSLEngine?) = Unit
                override fun getAcceptedIssuers(): Array<X509Certificate> = arrayOf()

                private fun record(chain: Array<out X509Certificate>?) {
                    phoneKey.complete(Fingerprints.of(chain!![0].publicKey.encoded))
                }
            }
            val keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(key, PASSWORD) }
            val context = SSLContext.getInstance("TLSv1.3").apply { init(keys.keyManagers, arrayOf(trust), null) }
            socket = (context.serverSocketFactory.createServerSocket(0, 4, InetAddress.getLoopbackAddress()) as SSLServerSocket).apply {
                needClientAuth = true
                enabledProtocols = protocols
            }
        }

        val port get() = socket.localPort

        /** Accepts one connection and gives it to [serve], on a thread of its own. */
        fun <T> serve(serve: (SSLSocket) -> T): CompletableFuture<T> = CompletableFuture.supplyAsync {
            (socket.accept() as SSLSocket).use { serve(it) }
        }

        override fun close() = socket.close()
    }

    private fun transport(identity: PhoneIdentity = phone, stepMs: Long = 5_000) =
        TlsTransport({ identity }, local = { if (it == LOOPBACK) InetAddress.getLoopbackAddress() else null }, stepMs = stepMs)

    /** A TCP listener on the loopback that gives each connection to [serve], on a thread of its own. */
    private fun listener(serve: (Socket) -> Unit): ServerSocket {
        val server = ServerSocket(0, 4, InetAddress.getLoopbackAddress())
        thread(isDaemon = true) {
            try {
                server.accept().use(serve)
            } catch (e: java.io.IOException) {
                // The test ended.
            }
        }
        return server
    }

    private fun millisSince(started: Long) = (System.nanoTime() - started) / 1_000_000

    /** A Keystore that fails is told as such, and the PC is sent nothing. */
    @Test
    fun aKeyThatCantBeMadeIsNoKey() = runBlocking {
        val broken = TlsTransport({ throw KeyStoreException("broken") }, local = { InetAddress.getLoopbackAddress() })
        assertThrows(LinkFailure.NoKey::class.java) { runBlocking { broken.fingerprint() } }
        ServerSocket(0, 4, InetAddress.getLoopbackAddress()).use { server ->
            assertThrows(LinkFailure.NoKey::class.java) { runBlocking { broken.connect(listOf(LOOPBACK), server.localPort, fingerprint(pcKey)) } }
            // Not even a TCP connection: nothing waits to be accepted.
            server.soTimeout = 300
            assertThrows(SocketTimeoutException::class.java) { server.accept() }
        }
        Unit
    }

    @Test
    fun aHandshakeWithThePinnedKeyCarriesTheLinesBothWays() = runBlocking {
        Pc(pcKey).use { pc ->
            val served = pc.serve { socket ->
                val line = LineReader(socket.inputStream).next()!!
                LineWriter(socket.outputStream).send(PcHello(PcInfo(2, "1.5.0", "DESKTOP-1", 7816, listOf("192.168.1.20"))))
                Pair(Codec.parse(line, End.PHONE), socket.session.protocol)
            }
            val connection = transport().connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
            assertEquals(LOOPBACK, connection.address)
            connection.send(PhoneHello(listOf(2), "0.1.0", "Pixel 6", null))
            assertEquals("DESKTOP-1", (connection.receive() as PcHello).info.pc)
            val (hello, protocol) = served.get(5, TimeUnit.SECONDS)
            assertEquals(PhoneHello(listOf(2), "0.1.0", "Pixel 6", null), hello)
            assertEquals("TLSv1.3", protocol)
            // The PC saw the phone's own key.
            assertEquals(phone.fingerprint, pc.phoneKey.get(5, TimeUnit.SECONDS))
            connection.close()
        }
    }

    /**
     * Closing writes TLS's close_notify, which Android refuses on its main thread, where the link
     * runs (NetworkOnMainThreadException on a Pixel 6): close() leaves it to io, and the PC sees
     * the end once io runs it.
     */
    @Test
    fun closingIsLeftToIoNotToTheCallersThread() = runBlocking {
        Pc(pcKey).use { pc ->
            val served = pc.serve { socket -> LineReader(socket.inputStream).next() }
            val io = Gate()
            val connection = TlsTransport({ phone }, local = { InetAddress.getLoopbackAddress() }, io = io)
                .connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
            io.held = true
            connection.close()
            assertEquals(1, io.waiting.size)
            delay(200)
            assertFalse(served.isDone)
            io.release()
            assertNull(served.get(5, TimeUnit.SECONDS))
        }
    }

    /**
     * Cancelling a read blocked in the socket closes it on io too, not on the caller's thread:
     * the read ends, and the cancelled caller with it, once io runs the close.
     */
    @Test
    fun cancellingABlockedReadLeavesTheCloseToIo() = runBlocking {
        Pc(pcKey).use { pc ->
            val served = pc.serve { socket -> LineReader(socket.inputStream).next() }
            val io = Gate()
            val connection = TlsTransport({ phone }, local = { InetAddress.getLoopbackAddress() }, io = io)
                .connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
            val reading = launch { connection.receive() }
            delay(200)
            io.held = true
            reading.cancel()
            withTimeoutOrNull(5_000) { while (io.waiting.isEmpty()) delay(10) }
            assertEquals(1, io.waiting.size)
            delay(200)
            assertFalse(served.isDone)
            assertFalse(reading.isCompleted)
            io.release()
            assertNull(served.get(5, TimeUnit.SECONDS))
            assertTrue(withTimeoutOrNull(5_000) { reading.join() } != null)
            assertTrue(reading.isCancelled)
        }
    }

    /** Runs on IO, but holds what it is given while [held]. */
    private class Gate : CoroutineDispatcher() {
        @Volatile
        var held = false
        val waiting = ConcurrentLinkedQueue<Runnable>()

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            if (held) waiting.add(block) else Dispatchers.IO.dispatch(context, block)
        }

        fun release() {
            held = false
            while (true) Dispatchers.IO.dispatch(EmptyCoroutineContext, waiting.poll() ?: break)
        }
    }

    @Test
    fun aPcWithAnotherKeyIsSentNothing() = runBlocking {
        Pc(otherKey).use { pc ->
            val served = pc.serve { socket ->
                try {
                    socket.inputStream.read()
                } catch (e: java.io.IOException) {
                    -2
                }
            }
            try {
                transport().connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
                fail("connected to another key")
            } catch (e: LinkFailure.OtherKey) {
                assertEquals(LOOPBACK, e.address)
            }
            // The PC read no byte of a message: the handshake failed, or the connection ended.
            assertTrue(served.get(5, TimeUnit.SECONDS) < 0)
        }
    }

    /**
     * The PC's certificate with another key: the pin matches the certificate, but the handshake's
     * signature can't. That is no refusal by the PC, whatever alert comes: the phone keeps its PC
     * (§3.4).
     */
    @Test
    fun anImpostorHoldingThePcsCertificateIsNoPc() = runBlocking {
        val impostor = KeyStore.getInstance("PKCS12").apply {
            load(null, null)
            setKeyEntry(ALIAS, otherKey.getKey(ALIAS, PASSWORD), PASSWORD, arrayOf(pcKey.getCertificate(ALIAS)))
        }
        Pc(impostor).use { pc ->
            val served = pc.serve { socket ->
                try {
                    socket.inputStream.read()
                } catch (e: java.io.IOException) {
                    -2
                }
            }
            try {
                transport().connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
                fail("connected to an impostor")
            } catch (e: LinkFailure.Unreachable) {
                assertTrue(e.message!!.contains("handshake"))
            }
            assertTrue(served.get(5, TimeUnit.SECONDS) < 0)
        }
    }

    /** A PC that drips its handshake, a byte at a time, is given up at one deadline for all of it. */
    @Test
    fun aDrippedHandshakeEndsAtItsDeadline() = runBlocking {
        listener { socket ->
            // A record header that announces 16 KiB, then its bytes one by one.
            socket.getOutputStream().apply { write(byteArrayOf(0x16, 0x03, 0x03, 0x40, 0x00)); flush() }
            repeat(100) {
                Thread.sleep(200)
                socket.getOutputStream().apply { write(0); flush() }
            }
        }.use { server ->
            val started = System.nanoTime()
            try {
                transport(stepMs = 1_000).connect(listOf(LOOPBACK), server.localPort, fingerprint(pcKey))
                fail("connected")
            } catch (e: LinkFailure.Unreachable) {
                assertTrue(e.message!!.contains("handshake"))
            }
            val took = millisSince(started)
            assertTrue("$took ms", took in 900..2_500)
        }
    }

    /** Stop or a new scan doesn't wait for a handshake: cancelling closes the socket. */
    @Test
    fun cancellingAConnectEndsItAtOnce() = runBlocking {
        listener { Thread.sleep(10_000) }.use { server ->
            val connecting = launch(Dispatchers.Default) {
                transport().connect(listOf(LOOPBACK), server.localPort, fingerprint(pcKey))
            }
            delay(300)
            val started = System.nanoTime()
            connecting.cancelAndJoin()
            assertTrue(millisSince(started) < 1_000)
        }
    }

    @Test
    fun tls12IsRefused() = runBlocking {
        Pc(pcKey, arrayOf("TLSv1.2")).use { pc ->
            pc.serve { socket -> runCatching { socket.startHandshake() } }
            try {
                transport().connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
                fail("TLS 1.2")
            } catch (e: LinkFailure.Unreachable) {
                assertTrue(e.message!!.contains("handshake"))
            }
        }
    }

    @Test
    fun aReceiveThatTimesOutClosesTheConnection() = runBlocking {
        Pc(pcKey).use { pc ->
            val served = pc.serve { socket ->
                socket.startHandshake()
                socket.inputStream.read()
            }
            val connection = transport().connect(listOf(LOOPBACK), pc.port, fingerprint(pcKey))
            val started = System.nanoTime()
            assertNull(withTimeoutOrNull(300) { connection.receive() })
            assertTrue((System.nanoTime() - started) / 1_000_000 < 3_000)
            // The PC sees the end: TLS's close_notify, then TCP's.
            assertEquals(-1, served.get(5, TimeUnit.SECONDS))
            try {
                connection.receive()
                fail("a closed connection")
            } catch (e: LinkFailure.Ended) {
                assertTrue(e.message!!.isNotEmpty())
            }
        }
    }

    @Test
    fun theTransportNeverConnectsOffTheLocalNetwork() = runBlocking {
        val started = System.nanoTime()
        try {
            TlsTransport({ phone }).connect(listOf("8.8.8.8", "127.0.0.1", "pc.example.com"), 7816, fingerprint(pcKey))
            fail("connected")
        } catch (e: LinkFailure.Unreachable) {
            assertTrue(e.message!!.contains("local network"))
        }
        // Refused before any connection: no time spent on one.
        assertTrue((System.nanoTime() - started) / 1_000_000 < 1_000)
    }

    @Test
    fun theRefusalIsToldApartFromOtherFailures() {
        // As Android's TLS (BoringSSL through Conscrypt) words a received alert, as measured on a
        // phone.
        val android = javax.net.ssl.SSLHandshakeException(
            "Read error: ssl=0x7b2e5e8f88: Failure in SSL library, usually a protocol error\n" +
                "error:10000419:SSL routines:OPENSSL_internal:TLSV1_ALERT_ACCESS_DENIED (external/boringssl/src/ssl/tls_record.cc:592 0x7b2e5e8f88:0x00000001)",
        )
        val jvm = javax.net.ssl.SSLHandshakeException("Received fatal alert: access_denied")
        val wrapped = java.io.IOException("read failed", javax.net.ssl.SSLException(android.message))
        for (e in listOf(android, jvm, wrapped)) assertTrue(e.message, Refusals.accessDenied(e))
        val others = listOf(
            javax.net.ssl.SSLHandshakeException("Received fatal alert: certificate_unknown"),
            javax.net.ssl.SSLHandshakeException("error:10000416:SSL routines:OPENSSL_internal:SSLV3_ALERT_CERTIFICATE_UNKNOWN"),
            java.net.SocketException("Connection reset"),
            java.net.SocketTimeoutException("Read timed out"),
            java.io.IOException(null as String?),
        )
        for (e in others) assertFalse(e.toString(), Refusals.accessDenied(e))
    }

    @Test
    fun keptPcsSurviveTheApp() {
        val file = Files.createTempDirectory("pcs").toFile().resolve("pcs.json")
        val pc = KeptPc(fingerprint(pcKey), "DESKTOP-1 \u2028\"é\"", 7816, listOf("192.168.1.20", "10.0.0.5"), 1_797_000_000_000L, null)
        FilePcStore(file).keep(pc)
        assertEquals(listOf(pc), FilePcStore(file).all())
        assertFalse(file.readText().contains("token", ignoreCase = true))
        val linked = pc.copy(linkedMs = 1_797_000_100_000L)
        FilePcStore(file).apply { keep(linked) }
        assertEquals(listOf(linked), FilePcStore(file).all())
        FilePcStore(file).forget(pc.fingerprint)
        assertTrue(FilePcStore(file).all().isEmpty())
        file.writeText("{not json")
        assertTrue(FilePcStore(file).all().isEmpty())
    }

    companion object {
        private const val LOOPBACK = "127.0.0.1"
        private val PASSWORD = "test-only".toCharArray()
        private lateinit var folder: File
        private lateinit var pcKey: KeyStore
        private lateinit var otherKey: KeyStore
        private lateinit var phone: PhoneIdentity

        private fun fingerprint(store: KeyStore) = Fingerprints.of(store.getCertificate(ALIAS).publicKey.encoded)

        private const val ALIAS = "key"

        /** An EC P-256 key and its self-signed certificate, made by the JDK's keytool. */
        private fun makeKey(name: String): KeyStore {
            val file = folder.resolve("$name.p12")
            val keytool = File(System.getProperty("java.home"), "bin/keytool").path
            val process = ProcessBuilder(
                keytool, "-genkeypair", "-alias", ALIAS, "-keyalg", "EC", "-groupname", "secp256r1", "-sigalg", "SHA256withECDSA",
                "-dname", "CN=$name", "-validity", "36500", "-storetype", "PKCS12", "-keystore", file.path,
                "-storepass", String(PASSWORD), "-keypass", String(PASSWORD),
            ).redirectErrorStream(true).start()
            val output = process.inputStream.readBytes().toString(Charsets.UTF_8)
            check(process.waitFor() == 0) { "keytool failed: $output" }
            return KeyStore.getInstance("PKCS12").apply { file.inputStream().use { load(it, PASSWORD) } }
        }

        @JvmStatic
        @BeforeClass
        fun keys() {
            folder = Files.createTempDirectory("tls-keys").toFile()
            pcKey = makeKey("pc")
            otherKey = makeKey("other")
            val phoneKey = makeKey("phone")
            phone = object : PhoneIdentity {
                override val certificate = phoneKey.getCertificate(ALIAS) as X509Certificate
                override val key = phoneKey.getKey(ALIAS, PASSWORD) as PrivateKey
                override val fingerprint = Fingerprints.of(certificate.publicKey.encoded)
            }
        }

        @JvmStatic
        @AfterClass
        fun clean() {
            folder.deleteRecursively()
        }
    }
}
