// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import com.ialto.apdustudio.BuildConfig
import com.ialto.apdustudio.link.Versions
import org.junit.Assert.assertEquals
import org.junit.Test

/** What Settings says of this build. */
class AboutTest {
    /** The link's versions this build speaks, as the update notices count them. */
    @Test
    fun settingsGiveThisBuildsVersionAndTheLinksVersions() {
        val about = About.ofThisApp()
        assertEquals(BuildConfig.VERSION_NAME, about.appVersion)
        assertEquals(Versions.SPOKEN.joinToString(", "), about.linkVersion)
        assertEquals("2", about.linkVersion)
    }
}
