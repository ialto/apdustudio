// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.captureToImage
import java.awt.image.BufferedImage
import java.io.File
import javax.imageio.ImageIO

/** Where the tests write what they draw, for a person to look at: `build/screenshots`. */
internal val screenshots = File(System.getProperty("apdustudio.screenshots") ?: "build/screenshots")

/**
 * The node as Android drew it, written to [file] as a PNG, and returned. With [alpha] false the
 * PNG has no alpha channel, which Google Play refuses in screenshots and feature graphics.
 */
internal fun SemanticsNodeInteraction.capturePng(file: File, alpha: Boolean = true): Bitmap {
    val bitmap = captureToImage().asAndroidBitmap()
    val pixels = IntArray(bitmap.width * bitmap.height)
    bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
    val image = BufferedImage(bitmap.width, bitmap.height, if (alpha) BufferedImage.TYPE_INT_ARGB else BufferedImage.TYPE_INT_RGB)
    image.setRGB(0, 0, bitmap.width, bitmap.height, pixels, 0, bitmap.width)
    file.parentFile?.mkdirs()
    check(ImageIO.write(image, "png", file)) { "No PNG writer for ${file.name}" }
    return bitmap
}
