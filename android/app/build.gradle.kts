// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

import com.android.build.api.artifact.SingleArtifact
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Properties
import java.util.zip.ZipFile

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/**
 * Copies files kept elsewhere in the repository into a folder of the build, under the names
 * Android needs, so that the app and the PC programs ship the very same files: the window's
 * font, the licences.
 */
abstract class CopyFromRepository : DefaultTask() {
    /** Each file's path in [outputDir], and the file it is copied from. */
    @get:Input
    abstract val copies: MapProperty<String, String>

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val sources: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        copies.get().forEach { (target, source) -> File(source).copyTo(out.resolve(target)) }
    }
}

/**
 * Writes `licences/THIRD-PARTY.txt`, the list of the libraries a build ships, from its runtime
 * classpath: the Licences screen follows the dependencies, never a list kept by hand.
 */
abstract class ThirdPartyNotices : DefaultTask() {
    /** Each library the build ships, as group:name:version. */
    @get:Input
    abstract val libraries: ListProperty<String>

    /** A group, with the groups under it, and who holds the copyright of its libraries. */
    @get:Input
    abstract val holders: MapProperty<String, String>

    /** What follows the libraries: what the dependencies don't say. */
    @get:Input
    abstract val closing: Property<String>

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun write() {
        val holders = holders.get()
        val byHolder = libraries.get().groupBy { library ->
            val group = library.substringBefore(':')
            val key = holders.keys.filter { group == it || group.startsWith("$it.") }.maxByOrNull { it.length }
                ?: throw GradleException(
                    "$library has no licence in the list of app/build.gradle.kts: read the licence its POM gives. " +
                        "If it is the Apache License 2.0, add its group to `apacheLibraries`; any other licence's text " +
                        "must ship with the app too.",
                )
            holders.getValue(key)
        }
        val text = buildString {
            appendLine("ApduStudio for Android ships the libraries below, all under the Apache License, Version 2.0,")
            appendLine("whose text is above. The build writes this list from the libraries it puts in the app.")
            appendLine()
            appendLine("Libraries: ${libraries.get().size}")
            for ((holder, list) in byHolder.toSortedMap()) {
                appendLine()
                appendLine("Copyright $holder:")
                list.map { it.substringBeforeLast(':') to it.substringAfterLast(':') }.sortedBy { it.first }
                    .forEach { (name, version) -> appendLine("  $name $version") }
            }
            appendLine()
            append(closing.get())
        }
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.resolve("licences").mkdirs()
        out.resolve("licences/THIRD-PARTY.txt").writeText(text)
    }
}

/**
 * Stops the release when its code still calls a way into Android's log:
 * what a bug report collects must hold no command, answer, token or key. R8 takes those calls
 * out (proguard-rules.pro); this reads the DEX of the APK and finds none left.
 */
abstract class CheckReleaseLogs : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val apks: DirectoryProperty

    @TaskAction
    fun check() {
        val found = sortedSetOf<String>()
        val files = apks.get().asFile.listFiles { file -> file.extension == "apk" }.orEmpty()
        if (files.isEmpty()) throw GradleException("No APK in ${apks.get().asFile}")
        for (apk in files) {
            ZipFile(apk).use { zip ->
                zip.entries().asSequence().filter { it.name.matches(Regex("classes\\d*\\.dex")) }.forEach { entry ->
                    val refs = methodRefs(zip.getInputStream(entry).use { it.readBytes() })
                    refs.filter { (type, name) -> LOGGING[type]?.let { it.isEmpty() || name in it } == true }
                        .forEach { (type, name) -> found += "${apk.name}: $type.$name" }
                }
            }
        }
        if (found.isNotEmpty()) {
            throw GradleException(
                "The release still calls into Android's log, which a bug report collects:\n  " + found.joinToString("\n  ") +
                    "\nproguard-rules.pro should take these calls out: R8 keeps a call whose result is used.",
            )
        }
    }

    /** The class and the name of each method the DEX refers to (its method_ids, DEX format). */
    private fun methodRefs(dex: ByteArray): List<Pair<String, String>> {
        val b = ByteBuffer.wrap(dex).order(ByteOrder.LITTLE_ENDIAN)
        fun string(i: Int): String {
            var o = b.getInt(b.getInt(0x3C) + 4 * i)
            // The length, in ULEB128: bytes with the top bit set, then one without.
            while (dex[o] < 0) o++
            o++
            var end = o
            while (dex[end] != 0.toByte()) end++
            return String(dex, o, end - o, Charsets.UTF_8)
        }
        fun type(i: Int) = string(b.getInt(b.getInt(0x44) + 4 * i))
        val methods = b.getInt(0x5C)
        return (0 until b.getInt(0x58)).map { i ->
            type(b.getShort(methods + 8 * i).toInt() and 0xFFFF) to string(b.getInt(methods + 8 * i + 4))
        }
    }

    private companion object {
        /** The ways into Android's log: all of a class's methods when none is named. */
        val LOGGING = mapOf(
            "Landroid/util/Log;" to emptySet(),
            "Ljava/io/PrintStream;" to setOf("print", "println", "printf", "format", "write", "append"),
            "Ljava/lang/Throwable;" to setOf("printStackTrace"),
            "Ljava/util/logging/Logger;" to setOf(
                "log", "logp", "logrb", "severe", "warning", "info", "config", "fine", "finer", "finest", "entering", "exiting", "throwing",
            ),
        )
    }
}

val repository = rootProject.layout.projectDirectory.dir("..")

fun CopyFromRepository.copy(target: String, source: String) {
    val file = repository.file(source).asFile
    copies.put(target, file.path)
    sources.from(file)
}

val repositoryFonts = tasks.register<CopyFromRepository>("repositoryFonts") {
    copy("font/ubuntu_regular.ttf", "assets/fonts/Ubuntu-Regular.ttf")
    outputDir.set(layout.buildDirectory.dir("generated/repository/res"))
}

val repositoryLicences = tasks.register<CopyFromRepository>("repositoryLicences") {
    copy("licences/LICENSE.txt", "LICENSE")
    copy("licences/UFL.txt", "assets/fonts/UFL.txt")
    copy("docs/privacy.md", "docs/privacy.md")
    outputDir.set(layout.buildDirectory.dir("generated/repository/assets"))
}

/**
 * The libraries' groups, all under the Apache License 2.0 (each POM says so), and who holds their
 * copyright. A library of another group stops the build until its licence is read and added.
 */
val apacheLibraries = mapOf(
    "androidx" to "The Android Open Source Project",
    "com.google.guava" to "The Guava Authors",
    "com.google.zxing" to "ZXing authors",
    "org.jetbrains" to "JetBrains s.r.o.",
    "org.jetbrains.kotlin" to "JetBrains s.r.o. and Kotlin Programming Language contributors",
    "org.jetbrains.kotlinx" to "JetBrains s.r.o. and contributors",
    "org.jspecify" to "The JSpecify Authors",
)

val fontsNotice = """
    The fonts, Ubuntu, Ubuntu Condensed and Ubuntu Mono (Copyright 2011 Canonical Ltd.), are
    shipped unmodified under the Ubuntu Font Licence 1.0, whose text is above.

""".trimIndent()

/** The version a release tag gives (android/RELEASING.md); 0.1.0, code 1, for any other build. */
val appVersionName = providers.gradleProperty("apdustudio.versionName").orElse("0.1.0")
val appVersionCode = providers.gradleProperty("apdustudio.versionCode").map {
    it.toIntOrNull() ?: throw GradleException("apdustudio.versionCode must be a whole number, not \"$it\" (android/RELEASING.md).")
}.orElse(1)

/**
 * The upload key, for a release signed on your own machine: from android/keystore.properties,
 * which git ignores (android/RELEASING.md). Null without the file: the release then builds
 * unsigned, as the release workflow wants it, which signs outside Gradle. Given in part, it stops
 * the build, naming what is missing, rather than build unsigned without saying so. No value is
 * ever printed.
 */
val uploadKey: Map<String, String>? = run {
    val text = providers.fileContents(rootProject.layout.projectDirectory.file("keystore.properties")).asText.orNull
        ?: return@run null
    val saved = Properties().apply { load(text.reader()) }
    val names = listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
    val missing = names.filter { saved.getProperty(it).isNullOrEmpty() }
    if (missing.isNotEmpty()) {
        throw GradleException(
            "android/keystore.properties lacks " + missing.joinToString() +
                ". Give all four, or remove the file for an unsigned release (android/RELEASING.md).",
        )
    }
    names.associateWith { saved.getProperty(it) }
}

android {
    namespace = "com.ialto.apdustudio"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "com.ialto.apdustudio"
        // Android 10: TLS 1.3 on by default and the low-latency Wi-Fi lock (smartphone.md).
        minSdk = 29
        targetSdk = 37
        versionCode = appVersionCode.get()
        versionName = appVersionName.get()
    }

    signingConfigs {
        if (uploadKey != null) {
            create("upload") {
                storeFile = rootProject.file(uploadKey.getValue("storeFile"))
                storePassword = uploadKey.getValue("storePassword")
                keyAlias = uploadKey.getValue("keyAlias")
                keyPassword = uploadKey.getValue("keyPassword")
            }
        }
    }

    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("upload")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.all { test ->
            // The screens are drawn by Robolectric's native graphics, as on a phone, with the
            // app's fonts; Android 14's image is the one Robolectric is given here.
            test.systemProperty("robolectric.graphicsMode", "NATIVE")
            test.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
            test.systemProperty("apdustudio.screenshots", layout.buildDirectory.dir("screenshots").get().asFile.path)
            // The link's transcripts and vectors, shared with ApduStudio's tests (docs/phone-link.md §14).
            val phoneLink = repository.dir("tests/phone-link")
            test.inputs.dir(phoneLink).withPropertyName("phoneLink").withPathSensitivity(PathSensitivity.RELATIVE)
            test.systemProperty("apdustudio.phoneLink", phoneLink.asFile.path)
            test.maxHeapSize = "2g"
        }
    }

    packaging {
        resources.excludes += setOf("META-INF/AL2.0", "META-INF/LGPL2.1", "META-INF/*.kotlin_module")
    }
}

androidComponents {
    onVariants { variant ->
        variant.sources.res?.addGeneratedSourceDirectory(repositoryFonts, CopyFromRepository::outputDir)
        variant.sources.assets?.addGeneratedSourceDirectory(repositoryLicences, CopyFromRepository::outputDir)
        val notices = tasks.register<ThirdPartyNotices>("${variant.name}ThirdPartyNotices") {
            libraries.set(
                variant.runtimeConfiguration.incoming.artifacts.resolvedArtifacts.map { artifacts ->
                    artifacts.mapNotNull { it.id.componentIdentifier as? ModuleComponentIdentifier }
                        .map { "${it.group}:${it.module}:${it.version}" }
                        .distinct()
                },
            )
            holders.set(apacheLibraries)
            closing.set(fontsNotice)
            outputDir.set(layout.buildDirectory.dir("generated/thirdParty/${variant.name}"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(notices, ThirdPartyNotices::outputDir)
    }
    // The tests check the manifest the release ships, merged with the libraries' (ManifestTest).
    onVariants(selector().withBuildType("release")) { variant ->
        // Every release build checks its own DEX (CheckReleaseLogs), and so does `check`.
        val logs = tasks.register<CheckReleaseLogs>("checkReleaseLogs") {
            apks.set(variant.artifacts.get(SingleArtifact.APK))
        }
        tasks.matching { it.name == "assembleRelease" }.configureEach { finalizedBy(logs) }
        tasks.matching { it.name == "check" }.configureEach { dependsOn(logs) }
        val notices = tasks.named<ThirdPartyNotices>("releaseThirdPartyNotices").flatMap { it.outputDir }
        tasks.withType<Test>().configureEach {
            inputs.dir(notices).withPropertyName("releaseNotices").withPathSensitivity(PathSensitivity.NONE)
            jvmArgumentProviders.add(
                CommandLineArgumentProvider { listOf("-Dapdustudio.releaseNotices=" + notices.get().asFile.resolve("licences/THIRD-PARTY.txt").path) },
            )
        }
        val manifest = variant.artifacts.get(SingleArtifact.MERGED_MANIFEST)
        tasks.withType<Test>().configureEach {
            inputs.file(manifest).withPropertyName("releaseManifest").withPathSensitivity(PathSensitivity.NONE)
            jvmArgumentProviders.add(CommandLineArgumentProvider { listOf("-Dapdustudio.releaseManifest=" + manifest.get().asFile.path) })
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    constraints {
        listOf(libs.androidx.core, libs.navigationevent, libs.navigationevent.compose).forEach {
            implementation(it)
            testImplementation(it)
        }
        testImplementation(libs.androidx.test.ext.junit)
    }
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.foundation)
    implementation(libs.activity.compose)
    implementation(libs.androidx.core)
    implementation(libs.coroutines.android)
    implementation(libs.zxing.core)

    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.androidx.test.core)
    testImplementation(libs.compose.ui.test.junit4)
    testImplementation(libs.coroutines.test)
}
