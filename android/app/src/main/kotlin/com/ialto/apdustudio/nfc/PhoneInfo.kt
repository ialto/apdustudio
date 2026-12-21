// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import android.content.Context
import android.nfc.NfcAdapter
import android.os.Build
import java.io.File

/** Where the phone's NFC antenna is, as far as Android says. */
sealed interface Antenna {
    /**
     * Declared by the phone: in millimetres from the top left corner of the phone, seen from the
     * screen, in portrait; on a phone of [deviceWidthMm] by [deviceHeightMm].
     */
    data class Declared(
        val xMm: Int,
        val yMm: Int,
        val deviceWidthMm: Int,
        val deviceHeightMm: Int,
        /** How many antennas the phone declares; [xMm] and [yMm] are the first one's. */
        val count: Int = 1,
    ) : Antenna

    /** Android 14 and later ask phones for it; this one doesn't give it. */
    data object NotGiven : Antenna

    /** Before Android 14, Android has no method for it. */
    data object NotBeforeAndroid14 : Antenna
}

/** The maker of the phone's NFC stack, and where that came from. */
data class NfcStack(val maker: String, val source: String)

/** What identifies this reader, as a PC/SC reader gives its vendor, model and firmware. */
data class PhoneInfo(
    val maker: String,
    val model: String,
    val androidRelease: String,
    val securityPatch: String,
    val stack: NfcStack?,
    val antenna: Antenna,
) {
    companion object {
        fun read(context: Context): PhoneInfo = PhoneInfo(
            maker = Build.MANUFACTURER,
            model = Build.MODEL,
            androidRelease = Build.VERSION.RELEASE,
            securityPatch = Build.VERSION.SECURITY_PATCH,
            stack = readStack(),
            antenna = readAntenna(context),
        )

        private fun readAntenna(context: Context): Antenna {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return Antenna.NotBeforeAndroid14
            val info = NfcAdapter.getDefaultAdapter(context)?.nfcAntennaInfo ?: return Antenna.NotGiven
            val first = info.availableNfcAntennas.firstOrNull() ?: return Antenna.NotGiven
            if (info.deviceWidth <= 0 || info.deviceHeight <= 0) return Antenna.NotGiven
            return Antenna.Declared(first.locationX, first.locationY, info.deviceWidth, info.deviceHeight, info.availableNfcAntennas.size)
        }

        /**
         * The stack's maker, when the phone's vendor files name it: the configuration file of
         * the maker's own NFC layer. Android has no method for it; a phone that keeps its files
         * from apps gives nothing.
         */
        private fun readStack(): NfcStack? {
            val names = try {
                File("/vendor/etc").list()
            } catch (e: SecurityException) {
                null
            } ?: return null
            return stackFromFileNames(names.toList())
        }

        /** The files that only one maker's NFC layer reads. `libnfc-brcm.conf` is Android's own, whatever the maker. */
        fun stackFromFileNames(names: List<String>): NfcStack? {
            val known = listOf(
                "libnfc-hal-st" to "ST",
                "libnfc-nxp" to "NXP",
                "libnfc-sec-vendor" to "SAMSUNG",
            )
            for ((prefix, maker) in known) {
                if (names.any { it.startsWith(prefix) && it.endsWith(".conf") }) return NfcStack(maker, "READ FROM THE PHONE’S FILES")
            }
            return null
        }
    }
}
