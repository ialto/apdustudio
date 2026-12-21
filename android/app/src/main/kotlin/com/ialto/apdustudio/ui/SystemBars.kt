// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import com.ialto.apdustudio.R

/**
 * The system bars' icons, and the window behind the plate, as dark or light as the plate. Both
 * bars stay transparent: the pages keep clear of them (`safeDrawing`), and a scrim would lay a
 * band behind the gesture handle. With three buttons, they lie on the plate, their icons as dark
 * or as light as it needs.
 */
fun ComponentActivity.plateBars(dark: Boolean) {
    val style = if (dark) SystemBarStyle.dark(Color.TRANSPARENT) else SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
    enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
    window.setBackgroundDrawableResource(if (dark) R.color.plate_dark else R.color.plate_light)
}
