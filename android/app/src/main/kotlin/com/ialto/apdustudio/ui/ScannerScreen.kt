// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.view.TextureView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.ialto.apdustudio.scan.QrCamera

/** The pairing code's scanner: the camera, asked for when the person scans. */
interface Scanner {
    /** Asks for the camera if it isn't granted, then [ready]; refused, the feed is told. */
    fun prepare(ready: () -> Unit)

    /** What the camera sees, read until a QR code is found. */
    @Composable
    fun Preview(modifier: Modifier, onCode: (String) -> Unit, onError: () -> Unit)
}

/** The back camera, through [QrCamera]. */
abstract class CameraScanner : Scanner {
    @Composable
    override fun Preview(modifier: Modifier, onCode: (String) -> Unit, onError: () -> Unit) {
        val context = LocalContext.current
        val code by rememberUpdatedState(onCode)
        val error by rememberUpdatedState(onError)
        val camera = remember { QrCamera(context, { code(it) }, { error() }) }
        DisposableEffect(camera) { onDispose { camera.stop() } }
        AndroidView(
            factory = { ctx ->
                TextureView(ctx).apply {
                    surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                        override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) = camera.start(surface)
                        override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) = fit(this@apply, camera)
                        override fun onSurfaceTextureDestroyed(surface: SurfaceTexture) = true
                        override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = fit(this@apply, camera)
                    }
                }
            },
            modifier = modifier,
        )
    }

    /**
     * Fills the square without stretching: the camera's frames, landscape as the sensor gives
     * them, come turned upright to a phone held upright, then fill the view as they are.
     */
    private fun fit(view: TextureView, camera: QrCamera) {
        val size = camera.size ?: return
        val width = minOf(size.width, size.height).toFloat()
        val height = maxOf(size.width, size.height).toFloat()
        val viewRatio = view.width.toFloat() / view.height
        val frameRatio = width / height
        val matrix = Matrix()
        if (frameRatio < viewRatio) {
            matrix.setScale(1f, viewRatio / frameRatio, view.width / 2f, view.height / 2f)
        } else {
            matrix.setScale(frameRatio / viewRatio, 1f, view.width / 2f, view.height / 2f)
        }
        view.setTransform(matrix)
    }
}

/**
 * The scanner's page: what the camera sees, in a square marked at its corners, and what to aim
 * at. No field to type a code: pairing is by the QR code only.
 */
@Composable
fun ScannerScreen(preview: @Composable (Modifier) -> Unit, onCancel: () -> Unit, onTouch: () -> Unit = {}) {
    val p = LocalPlate.current
    PlatePage("SCAN THE PAIRING CODE", onCancel, onTouch) {
        Box(
            Modifier.fillMaxWidth().padding(top = 10.dp).aspectRatio(1f)
                .clip(RoundedCornerShape(16.dp))
                .background(p.bezel)
                .border(1.dp, p.keyBorder, RoundedCornerShape(16.dp))
                .semantics { contentDescription = "What the camera sees" },
        ) {
            preview(Modifier.fillMaxSize())
            Box(Modifier.fillMaxSize().padding(28.dp).corners())
        }
        BasicText(
            "Point the camera at the pairing code in ApduStudio’s Phones dialog, on the PC you pair with. The phone reads it by itself.",
            Modifier.padding(top = 14.dp),
            style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 15.sp, lineHeight = 22.sp, color = p.ink),
        )
        BasicText(
            "The camera only looks for the code: nothing it sees is kept. There is no code to type.",
            Modifier.padding(top = 8.dp),
            style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 13.sp, lineHeight = 19.sp, color = p.sub2),
        )
    }
}

/** The four corners of the aiming square, in the lamps' amber, which reads over what the camera sees. */
private fun Modifier.corners() = drawWithContent {
    drawContent()
    val arm = size.minDimension * 0.14f
    val stroke = 3.dp.toPx()
    for ((x, y) in listOf(0f to 0f, size.width to 0f, 0f to size.height, size.width to size.height)) {
        val dx = if (x == 0f) arm else -arm
        val dy = if (y == 0f) arm else -arm
        drawLine(Lamps.amber, Offset(x, y), Offset(x + dx, y), stroke)
        drawLine(Lamps.amber, Offset(x, y), Offset(x, y + dy), stroke)
    }
}
