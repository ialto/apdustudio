// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// Kotlin is built into the Android Gradle plugin from version 9: no org.jetbrains.kotlin.android.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
