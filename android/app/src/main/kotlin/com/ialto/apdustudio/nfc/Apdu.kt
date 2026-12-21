// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Outcome

/** A command's form as ISO/IEC 7816-4 lays out its cases (phone-link.md §9.2). */
data class ApduForm(
    /** `1`, `2S`, `3S`, `4S`, `2E`, `3E`, `4E`, or `none` for a command of no case. */
    val case: String,
    /** Nc, the data's length. */
    val nc: Int,
    /** Ne, the answer's length expected: 256 for a command of no case. */
    val ne: Int,
    /** Whether it is in extended form. */
    val extended: Boolean,
) {
    companion object {
        fun of(apdu: ByteArray): ApduForm {
            val n = apdu.size
            if (n == 4) return ApduForm("1", 0, 0, false)
            if (n < 4) return none()
            val b5 = apdu[4].u()
            if (n == 5) return ApduForm("2S", 0, if (b5 == 0) 256 else b5, false)
            if (b5 != 0) {
                if (n == 5 + b5) return ApduForm("3S", b5, 0, false)
                if (n == 6 + b5) return ApduForm("4S", b5, apdu[n - 1].u().let { if (it == 0) 256 else it }, false)
                return none()
            }
            if (n < 7) return none()
            if (n == 7) return ApduForm("2E", 0, ((apdu[5].u() shl 8) or apdu[6].u()).let { if (it == 0) 65_536 else it }, true)
            val l = (apdu[5].u() shl 8) or apdu[6].u()
            if (l == 0) return none()
            if (n == 7 + l) return ApduForm("3E", l, 0, true)
            if (n == 9 + l) return ApduForm("4E", l, ((apdu[n - 2].u() shl 8) or apdu[n - 1].u()).let { if (it == 0) 65_536 else it }, true)
            return none()
        }

        private fun none() = ApduForm("none", 0, 256, false)

        private fun Byte.u() = toInt() and 0xFF

        /**
         * Android's timeout for a command (§9.3): it bounds the whole command, so it is the
         * card's time and a transfer at 4 KB/s, ⌈(n + Ne + 2) / 4⌉ ms.
         */
        fun nfcTimeout(timeoutMs: Int, apdu: ByteArray): Int = timeoutMs + (apdu.size + of(apdu).ne + 2 + 3) / 4
    }
}

/** How Android's `transceive` failed, by its exception (§9.3). */
enum class NfcFailure {
    /** `TagLostException`. */
    TAG_LOST,

    /** Another `IOException`. */
    IO,

    /** `SecurityException`: a tag object out of date, the card having left and come back. */
    STALE,

    /** `IllegalStateException`: the tag object isn't connected; nothing went to the card. */
    NOT_CONNECTED,
}

/** A failed `transceive`'s outcome, outside a cancel (§9.3; the vectors `classify`). */
object Classify {
    /**
     * Android reports a card that doesn't answer in time as lost, up to 0.1 s after the NFC
     * timeout: a failure from 10 ms before it on is a time out.
     */
    const val TIMEOUT_MARGIN_MS = 10

    /** Whether a `TagLostException` or an `IOException` that came [afterNanos] is a time out. */
    fun timedOut(afterNanos: Long, nfcTimeoutMs: Int) = afterNanos >= (nfcTimeoutMs - TIMEOUT_MARGIN_MS) * 1_000_000L

    fun outcome(failure: NfcFailure, afterNanos: Long, nfcTimeoutMs: Int, presentAfter: Boolean): Outcome = when (failure) {
        NfcFailure.STALE -> Outcome.STALE
        NfcFailure.NOT_CONNECTED -> if (presentAfter) Outcome.FAILED else Outcome.LOST
        NfcFailure.TAG_LOST, NfcFailure.IO -> when {
            timedOut(afterNanos, nfcTimeoutMs) -> Outcome.TIMEOUT
            presentAfter -> Outcome.FAILED
            else -> Outcome.LOST
        }
    }
}
