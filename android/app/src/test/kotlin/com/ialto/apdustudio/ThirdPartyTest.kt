// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The list of libraries the release ships, as the build writes it from the dependencies. */
class ThirdPartyTest {
    private val text = File(System.getProperty("apdustudio.releaseNotices") ?: error("run by Gradle, which names the file")).readText()
    private val libraries = text.lines().filter { it.startsWith("  ") }.map { it.trim().substringBefore(' ') }

    @Test
    fun theLibrariesTheAppIsBuiltWithAreListed() {
        for (library in listOf("org.jetbrains.kotlin:kotlin-stdlib", "org.jetbrains.kotlinx:kotlinx-coroutines-android", "androidx.core:core", "androidx.activity:activity-compose", "androidx.compose.foundation:foundation-android", "com.google.zxing:core")) {
            assertTrue(library, library in libraries)
        }
        assertTrue(text.contains("Libraries: ${libraries.size}\n"))
    }

    @Test
    fun theTestsLibrariesAreNot() {
        for (word in listOf("junit", "robolectric", "androidx.test", "ui-test", "coroutines-test")) {
            assertFalse(word, libraries.any { word in it })
        }
    }

    @Test
    fun eachLibraryHasItsCopyrightAndTheFontsFollow() {
        assertTrue(text.contains("Copyright The Android Open Source Project:\n  androidx."))
        assertTrue(text.contains("Copyright JetBrains s.r.o. and Kotlin Programming Language contributors:\n  org.jetbrains.kotlin:"))
        assertTrue(text.contains("Copyright ZXing authors:\n  com.google.zxing:core 3.5.4"))
        assertTrue(text.trimEnd().endsWith("shipped unmodified under the Ubuntu Font Licence 1.0, whose text is above."))
        assertEquals("each library once", libraries.size, libraries.toSet().size)
    }
}
