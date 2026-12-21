// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.scan

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Size
import android.view.Surface
import java.util.concurrent.Executor

/**
 * The back camera through Android's Camera2, for the pairing code only: it shows what it sees on
 * [preview] and reads each frame until one holds a QR code. Nothing is kept: each frame is read,
 * then dropped. [onCode] and [onError] are called on the main thread, once.
 */
class QrCamera(
    private val context: Context,
    private val onCode: (String) -> Unit,
    private val onError: () -> Unit,
) {
    private val thread = HandlerThread("qr-camera").apply { start() }
    private val handler = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())
    private val executor = Executor { handler.post(it) }
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var luminance = ByteArray(0)

    @Volatile
    private var ended = false

    /** The size of the frames, landscape as the sensor gives them; null until the camera is chosen. */
    @Volatile
    var size: Size? = null
        private set

    /** Opens the camera onto [preview]; the camera permission must be granted. */
    @SuppressLint("MissingPermission")
    fun start(preview: SurfaceTexture) {
        handler.post {
            try {
                val manager = context.getSystemService(CameraManager::class.java)
                val id = manager.cameraIdList.firstOrNull {
                    manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
                } ?: manager.cameraIdList.firstOrNull() ?: return@post fail()
                val map = manager.getCameraCharacteristics(id).get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: return@post fail()
                val chosen = map.getOutputSizes(ImageFormat.YUV_420_888)
                    .filter { it.width * it.height <= MAX_PIXELS && it.width > it.height }
                    .maxByOrNull { it.width * it.height } ?: return@post fail()
                size = chosen
                preview.setDefaultBufferSize(chosen.width, chosen.height)
                val frames = ImageReader.newInstance(chosen.width, chosen.height, ImageFormat.YUV_420_888, 2)
                frames.setOnImageAvailableListener({ read(it) }, handler)
                reader = frames
                manager.openCamera(id, executor, object : CameraDevice.StateCallback() {
                    override fun onOpened(camera: CameraDevice) {
                        if (ended) return camera.close()
                        device = camera
                        configure(camera, Surface(preview), frames)
                    }

                    override fun onDisconnected(camera: CameraDevice) = camera.close()

                    override fun onError(camera: CameraDevice, error: Int) {
                        camera.close()
                        fail()
                    }
                })
            } catch (e: CameraAccessException) {
                fail()
            } catch (e: SecurityException) {
                fail()
            }
        }
    }

    private fun configure(camera: CameraDevice, preview: Surface, frames: ImageReader) {
        val outputs = listOf(OutputConfiguration(preview), OutputConfiguration(frames.surface))
        val callback = object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(configured: CameraCaptureSession) {
                if (ended) return configured.close()
                session = configured
                try {
                    val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                        addTarget(preview)
                        addTarget(frames.surface)
                        set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                    }
                    configured.setRepeatingRequest(request.build(), null, handler)
                } catch (e: CameraAccessException) {
                    fail()
                } catch (e: IllegalStateException) {
                    // Closed while starting.
                }
            }

            override fun onConfigureFailed(failed: CameraCaptureSession) = fail()
        }
        try {
            camera.createCaptureSession(SessionConfiguration(SessionConfiguration.SESSION_REGULAR, outputs, executor, callback))
        } catch (e: CameraAccessException) {
            fail()
        }
    }

    /** Reads the latest frame's brightness, then lets the frame go. */
    private fun read(frames: ImageReader) {
        val image = try {
            frames.acquireLatestImage()
        } catch (e: IllegalStateException) {
            null
        } ?: return
        try {
            if (ended) return
            val plane = image.planes[0]
            val buffer = plane.buffer
            val needed = plane.rowStride * image.height
            if (luminance.size < needed) luminance = ByteArray(needed)
            buffer.get(luminance, 0, buffer.remaining())
            val text = QrDecoder.decode(luminance, image.width, image.height, plane.rowStride) ?: return
            ended = true
            main.post { onCode(text) }
        } finally {
            image.close()
        }
    }

    private fun fail() {
        if (ended) return
        ended = true
        main.post(onError)
    }

    /** Closes the camera and its thread; nothing is called after. */
    fun stop() {
        ended = true
        handler.post {
            session?.close()
            device?.close()
            reader?.close()
            session = null
            device = null
            reader = null
            luminance = ByteArray(0)
            thread.quitSafely()
        }
    }

    private companion object {
        /** Enough to read a code on a PC's screen, small enough to read each frame fast. */
        const val MAX_PIXELS = 1920 * 1080
    }
}
