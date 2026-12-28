// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.nfc.Antenna

/** A screen's size in pixels and their density, as Android gives them. */
data class ScreenGeometry(val widthPx: Int, val heightPx: Int, val xdpi: Float, val ydpi: Float)

/**
 * Where the antenna falls on the screen. Android gives its place in millimetres from the top
 * left corner of the phone, seen from the screen; the screen's size in millimetres comes from
 * its pixels and their density. Where the screen sits in the phone's body Android doesn't say:
 * it is taken as centred, an error of a few millimetres beside a card of 85.6 by 54.
 */
object AntennaMark {
    private const val MM_PER_INCH = 25.4f

    /** The antenna's place in pixels from the screen's top left corner, or null when it falls off the screen. */
    fun onScreen(antenna: Antenna.Declared, screen: ScreenGeometry): Pair<Float, Float>? =
        position(antenna, screen)?.takeIf { (x, y) -> x in 0f..screen.widthPx.toFloat() && y in 0f..screen.heightPx.toFloat() }

    /**
     * The antenna's place in pixels from the screen's top left corner, off the screen too (above
     * it, a negative y), or null when the screen's size is unknown.
     */
    fun position(antenna: Antenna.Declared, screen: ScreenGeometry): Pair<Float, Float>? {
        if (screen.xdpi <= 0f || screen.ydpi <= 0f) return null
        val screenWidthMm = screen.widthPx / screen.xdpi * MM_PER_INCH
        val screenHeightMm = screen.heightPx / screen.ydpi * MM_PER_INCH
        val left = (antenna.deviceWidthMm - screenWidthMm) / 2
        val top = (antenna.deviceHeightMm - screenHeightMm) / 2
        val x = (antenna.xMm - left) / MM_PER_INCH * screen.xdpi
        val y = (antenna.yMm - top) / MM_PER_INCH * screen.ydpi
        return x to y
    }
}
