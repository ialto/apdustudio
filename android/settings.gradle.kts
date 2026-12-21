// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// ApduStudio for Android: the phone as a contactless reader for ApduStudio on a PC
// (docs/studies/smartphone.md). Built apart from the Rust programs, with its own Gradle wrapper.

pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "apdustudio-android"
include(":app")
