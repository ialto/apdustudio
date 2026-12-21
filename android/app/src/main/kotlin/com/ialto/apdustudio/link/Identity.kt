// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.math.BigInteger
import java.net.Socket
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.Principal
import java.security.PrivateKey
import java.security.cert.X509Certificate
import java.security.spec.ECGenParameterSpec
import java.util.Date
import javax.net.ssl.SSLEngine
import javax.net.ssl.X509ExtendedKeyManager
import javax.security.auth.x500.X500Principal

/** The phone's key and certificate (phone-link.md §3.4), which it presents on every connection. */
interface PhoneIdentity {
    /** The fingerprint of its key: the SHA-256 of its SubjectPublicKeyInfo. */
    val fingerprint: Bytes

    /** Presents [certificate] and signs with [key] in the TLS handshake. */
    val key: PrivateKey
    val certificate: X509Certificate
}

/** The key manager that always presents [identity], whatever the PC asks. */
class IdentityKeyManager(private val identity: PhoneIdentity) : X509ExtendedKeyManager() {
    override fun chooseClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, socket: Socket?) = ALIAS
    override fun chooseEngineClientAlias(keyType: Array<out String>?, issuers: Array<out Principal>?, engine: SSLEngine?) = ALIAS
    override fun getCertificateChain(alias: String?) = if (alias == ALIAS) arrayOf(identity.certificate) else null
    override fun getPrivateKey(alias: String?) = if (alias == ALIAS) identity.key else null
    override fun getClientAliases(keyType: String?, issuers: Array<out Principal>?) = arrayOf(ALIAS)
    override fun getServerAliases(keyType: String?, issuers: Array<out Principal>?): Array<String>? = null
    override fun chooseServerAlias(keyType: String?, issuers: Array<out Principal>?, socket: Socket?): String? = null

    private companion object {
        const val ALIAS = "phone"
    }
}

/**
 * The phone's identity in the Android Keystore, which never lets the key out: an EC key on the
 * P-256 curve, in StrongBox where the phone has it, made at first use and kept until the app is
 * uninstalled. The Keystore signs its certificate with the key itself.
 */
class KeystoreIdentity private constructor(override val key: PrivateKey, override val certificate: X509Certificate) : PhoneIdentity {
    override val fingerprint: Bytes = Fingerprints.of(certificate.publicKey.encoded)

    companion object {
        private const val ALIAS = "apdustudio-link"

        /** The identity, made the first time; slow then (StrongBox may take a second). */
        @Synchronized
        fun load(): KeystoreIdentity {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            if (!store.containsAlias(ALIAS)) make()
            val entry = store.getEntry(ALIAS, null) as KeyStore.PrivateKeyEntry
            return KeystoreIdentity(entry.privateKey, entry.certificate as X509Certificate)
        }

        /**
         * In StrongBox first. Any failure of that attempt falls back to the Keystore's own:
         * a phone without StrongBox says so, but some fail its key otherwise (a ProviderException).
         */
        private fun make() {
            try {
                generate(strongBox = true)
            } catch (e: Exception) {
                KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(ALIAS)
                generate(strongBox = false)
            }
        }

        private fun generate(strongBox: Boolean) {
            // DIGEST_NONE: Android's TLS hands the Keystore the handshake's digest to sign.
            val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256)
                .setCertificateSubject(X500Principal("CN=ApduStudio for Android"))
                .setCertificateSerialNumber(BigInteger.ONE)
                .setCertificateNotBefore(Date(0))
                // RFC 5280's "no expiry", 9999-12-31 23:59:59 UTC (§3.4).
                .setCertificateNotAfter(Date(253_402_300_799_000L))
                .setIsStrongBoxBacked(strongBox)
                .build()
            KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore").apply { initialize(spec) }.generateKeyPair()
        }
    }
}
