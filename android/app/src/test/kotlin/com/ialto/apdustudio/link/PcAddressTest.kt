// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Only a PC on the local network, written as an IPv4 address (protocol v1). */
class PcAddressTest {
    private fun refusal(text: String): String {
        val checked = PcAddress.check(text)
        assertTrue(text, checked is PcAddress.Checked.Refused)
        return (checked as PcAddress.Checked.Refused).why
    }

    @Test
    fun localAddressesAreTaken() {
        for (text in listOf("192.168.1.20", "10.0.0.5", "172.16.0.1", "172.31.255.254", "169.254.10.10")) {
            val checked = PcAddress.check(text)
            assertTrue(text, checked is PcAddress.Checked.Local)
            assertEquals(text, (checked as PcAddress.Checked.Local).address.hostAddress)
        }
    }

    @Test
    fun addressesOffTheLocalNetworkAreRefused() {
        for (text in listOf("172.32.0.1", "172.15.255.255", "8.8.8.8", "100.64.0.1", "127.0.0.1", "0.0.0.0", "255.255.255.255", "224.0.0.1", "::ffff:8.8.8.8")) {
            assertTrue(text, refusal(text).contains("isn’t on a local network"))
        }
    }

    @Test
    fun ipv6AddressesAreRefusedLocalOnesIncluded() {
        for (text in listOf("fd12:3456:789a::1", "fe80::1c2b:3cff:fe4d:5e6f", "::1", "2001:db8::1", "FD00:0:0:0:0:0:0:1")) {
            assertTrue(text, refusal(text).contains("only over IPv4"))
        }
    }

    @Test
    fun namesAndOddWritingsAreRefusedWithoutALookUp() {
        for (text in listOf("pc.local", "localhost", "desktop-1", "example.com", "", "192.168.1", "192.168.1.2.3", "192.168.001.002", "192.168.1.256", "0x0a.0.0.1", "192.168.1.20:7816", "[fd00::1]", "fe80::1%wlan0", " 192.168.1.20", "1e2.0.0.1", "١٩٢.١٦٨.١.٢")) {
            assertTrue(text, refusal(text).contains("isn’t an IP address"))
        }
    }

    /** An IPv4 address mapped in IPv6 is judged by its IPv4 address (phone-link.md §3.2). */
    @Test
    fun aMappedAddressIsJudgedByItsIpv4Address() {
        assertEquals("192.168.1.20", (PcAddress.check("::ffff:192.168.1.20") as PcAddress.Checked.Local).address.hostAddress)
        assertTrue(PcAddress.isLocal("::FFFF:10.0.0.5"))
    }

    /** The address comes from the code or the PC: a refusal quotes it cleaned and cut (§5.2). */
    @Test
    fun aRefusalQuotesTheAddressCleanedAndCut() {
        assertEquals("“192.168.1.20 x” isn’t an IP address: the code must give the PC’s address, not a name.", refusal("192.168.1.20\u0007\u202E\nx"))
        val long = refusal("a".repeat(500))
        assertTrue(long, long.startsWith("“" + "a".repeat(45) + "”"))
    }

    @Test
    fun theRefusalSaysWhy() {
        assertEquals(
            PcAddress.Checked.Refused("8.8.8.8 isn’t on a local network: the phone links only to a PC on the same network."),
            PcAddress.check("8.8.8.8"),
        )
        assertEquals(
            PcAddress.Checked.Refused("fd00::1 is an IPv6 address: this version links only over IPv4, to a PC on the same network."),
            PcAddress.check("fd00::1"),
        )
    }
}
