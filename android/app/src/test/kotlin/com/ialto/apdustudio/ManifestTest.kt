// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/**
 * The manifest the release ships, merged with the libraries': what the app may do, and what
 * other apps may reach of it. A library that adds a permission or a component fails this test.
 */
class ManifestTest {
    private val android = "http://schemas.android.com/apk/res/android"

    private val manifest: Element by lazy {
        val path = System.getProperty("apdustudio.releaseManifest")
        assertNotNull("run through Gradle, which gives the merged manifest's path", path)
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        factory.newDocumentBuilder().parse(File(path!!)).documentElement
    }

    private fun elements(name: String): List<Element> {
        val nodes = manifest.getElementsByTagName(name)
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }

    private fun Element.attr(name: String) = getAttributeNS(android, name)

    @Test
    fun theApplicationId() {
        assertEquals("com.ialto.apdustudio", manifest.getAttribute("package"))
    }

    @Test
    fun onlyThePermissionsTheReaderNeeds() {
        assertEquals(
            setOf(
                "android.permission.NFC",
                "android.permission.VIBRATE",
                // The link to a PC on the local network, its Wi-Fi's low latency, and the camera that reads its pairing code.
                "android.permission.INTERNET",
                "android.permission.ACCESS_LOCAL_NETWORK",
                "android.permission.WAKE_LOCK",
                "android.permission.CAMERA",
                // AndroidX's own, signature-level: it keeps its receivers to this app.
                "com.ialto.apdustudio.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION",
            ),
            elements("uses-permission").map { it.attr("name") }.toSet(),
        )
    }

    /** NFC is required; the camera isn't, so a phone without one still reads cards. */
    @Test
    fun onlyNfcIsRequired() {
        val features = elements("uses-feature").associate { it.attr("name") to it.attr("required") }
        assertEquals(mapOf("android.hardware.nfc" to "true", "android.hardware.camera.any" to "false"), features)
    }

    @Test
    fun theLauncherIsTheOnlyComponentOthersReach() {
        val components = listOf("activity", "activity-alias", "service", "receiver", "provider").flatMap { elements(it) }
        val exported = components.filter { it.attr("exported") == "true" }.map { it.attr("name") }
        assertEquals(listOf("com.ialto.apdustudio.MainActivity"), exported)
    }

    /**
     * The phone's theme, a keyboard and the navigation changing are handled in place: making the
     * activity again would end reader mode. Nothing else, so that the window's size and the
     * screen's density make it again, as [MainActivity] reads them once.
     */
    @Test
    fun theReaderTakesThemeKeyboardAndNavigationInPlace() {
        val main = elements("activity").single { it.attr("name") == "com.ialto.apdustudio.MainActivity" }
        assertEquals(setOf("keyboard", "keyboardHidden", "navigation", "uiMode"), main.attr("configChanges").split("|").toSet())
    }

    /**
     * One intent filter, the launcher's: no link, web page or other app opens the app with data
     * of its own, an App Link included.
     */
    @Test
    fun theOnlyIntentFilterIsTheLaunchers() {
        val filters = elements("intent-filter").map { filter ->
            val owner = (filter.parentNode as Element).attr("name")
            val children = (0 until filter.childNodes.length).map { filter.childNodes.item(it) }.filterIsInstance<Element>()
            val parts = children.map { "${it.tagName}=${it.attr("name").ifEmpty { "…" }}" }.sorted()
            val verify = if (filter.attr("autoVerify").isNotEmpty()) " autoVerify" else ""
            "$owner: ${parts.joinToString(" ")}$verify"
        }
        assertEquals(
            listOf("com.ialto.apdustudio.MainActivity: action=android.intent.action.MAIN category=android.intent.category.LAUNCHER"),
            filters,
        )
    }

    @Test
    fun noCardEmulation() {
        assertTrue("no service at all", elements("service").isEmpty())
        val text = elements("action").map { it.attr("name") } + elements("permission").map { it.attr("name") }
        assertTrue(text.none { it.contains("HOST_APDU_SERVICE") || it.contains("OFF_HOST_APDU_SERVICE") || it.contains("BIND_NFC_SERVICE") })
    }

    @Test
    fun nothingGoesIntoABackupOrToANewPhone() {
        val application = elements("application").single()
        assertEquals("false", application.attr("allowBackup"))
        assertTrue(application.attr("dataExtractionRules").isNotEmpty())
    }
}
