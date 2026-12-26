@file:Suppress("DEPRECATION") // android.hardware.Camera: available since API 1, no extra library, enough for QR.

package io.github.yacoanix.sidedeck

import android.app.Activity
import android.content.Intent
import android.hardware.Camera
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView

/**
 * Camera preview that looks for a SideDeck pairing QR and returns its text ([EXTRA_TEXT]) to the pairing screen.
 * Frames are decoded in memory and never stored. The camera is only open while the screen is in front: it is released
 * on pause, when a code is found and on leaving. The caller has already obtained the CAMERA permission.
 */
class QrScanActivity : Activity(), SurfaceHolder.Callback {
    private lateinit var preview: SurfaceView
    private lateinit var status: TextView
    private val decoder = QrDecoder()

    private var thread: HandlerThread? = null
    private var handler: Handler? = null
    private var surface: SurfaceHolder? = null
    private var resumed = false
    private var facing = Camera.CameraInfo.CAMERA_FACING_BACK

    /** Only touched on the camera thread. */
    private var camera: Camera? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setContentView(R.layout.activity_qr_scan)
        preview = findViewById(R.id.preview)
        status = findViewById(R.id.scan_status)
        facing = savedInstanceState?.getInt(KEY_FACING, facing) ?: facing
        preview.holder.addCallback(this)
        findViewById<Button>(R.id.scan_cancel).setOnClickListener { finish() }
        val switch = findViewById<Button>(R.id.switch_camera)
        switch.visibility = if (Camera.getNumberOfCameras() > 1) View.VISIBLE else View.GONE
        switch.setOnClickListener {
            stop()
            facing = if (facing == Camera.CameraInfo.CAMERA_FACING_BACK) {
                Camera.CameraInfo.CAMERA_FACING_FRONT
            } else {
                Camera.CameraInfo.CAMERA_FACING_BACK
            }
            start()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_FACING, facing)
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        start()
    }

    override fun onPause() {
        resumed = false
        stop()
        super.onPause()
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        surface = holder
        start()
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        surface = null
        stop()
    }

    private fun start() {
        val holder = surface ?: return
        if (!resumed || thread != null) return
        val cameraThread = HandlerThread("qr-camera").apply { start() }
        thread = cameraThread
        handler = Handler(cameraThread.looper).also { h ->
            val wanted = facing
            h.post { open(holder, wanted) }
        }
    }

    /** Releases the camera and waits for it, so it is free by the time this returns. */
    private fun stop() {
        val cameraThread = thread ?: return
        handler?.post(::release)
        cameraThread.quitSafely()
        try {
            cameraThread.join(JOIN_MS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        thread = null
        handler = null
    }

    private fun release() {
        camera?.let {
            it.setPreviewCallbackWithBuffer(null)
            it.stopPreview()
            it.release()
        }
        camera = null
    }

    /** Camera thread: preview callbacks arrive on this thread too, one buffer at a time. */
    private fun open(holder: SurfaceHolder, wanted: Int) {
        try {
            val info = Camera.CameraInfo()
            val id = (0 until Camera.getNumberOfCameras()).firstOrNull {
                Camera.getCameraInfo(it, info)
                info.facing == wanted
            } ?: 0
            Camera.getCameraInfo(id, info)
            val opened = Camera.open(id) ?: throw IllegalStateException("no camera")
            camera = opened
            opened.setDisplayOrientation(displayOrientation(info))
            val parameters = opened.parameters
            val size = parameters.supportedPreviewSizes.minByOrNull {
                kotlin.math.abs(it.width * it.height - TARGET_PIXELS)
            } ?: parameters.previewSize
            parameters.setPreviewSize(size.width, size.height)
            val modes = parameters.supportedFocusModes.orEmpty()
            val focus = FOCUS_MODES.firstOrNull { it in modes }
            if (focus != null) parameters.focusMode = focus
            opened.parameters = parameters
            val rotated = displayOrientation(info) % 180 != 0
            runOnUiThread { fitPreview(if (rotated) size.height else size.width, if (rotated) size.width else size.height) }

            val bytes = size.width * size.height * 3 / 2 // NV21, the default preview format
            opened.addCallbackBuffer(ByteArray(bytes))
            opened.setPreviewCallbackWithBuffer { data, source -> frame(data, source, size.width, size.height) }
            opened.setPreviewDisplay(holder)
            opened.startPreview()
            if (focus == Camera.Parameters.FOCUS_MODE_AUTO || focus == Camera.Parameters.FOCUS_MODE_MACRO) refocus()
        } catch (_: Exception) {
            release()
            runOnUiThread { status.setText(R.string.scan_camera_failed) }
        }
    }

    /** One-shot focus modes have to be asked again and again. */
    private fun refocus() {
        val current = camera ?: return
        try {
            current.autoFocus(null)
        } catch (_: RuntimeException) {
            // Focusing is best effort.
        }
        handler?.postDelayed(::refocus, REFOCUS_MS)
    }

    private fun frame(data: ByteArray, source: Camera, width: Int, height: Int) {
        val text = decoder.decode(data, width, height)
        if (text != null && text.startsWith(QrPayload.PREFIX)) {
            release()
            runOnUiThread {
                if (!isFinishing) {
                    setResult(RESULT_OK, Intent().putExtra(EXTRA_TEXT, text))
                    finish()
                }
            }
            return
        }
        if (text != null) runOnUiThread { status.setText(R.string.scan_not_sidedeck) }
        source.addCallbackBuffer(data)
    }

    private fun displayOrientation(info: Camera.CameraInfo): Int {
        val degrees = when (windowManager.defaultDisplay.rotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        return if (info.facing == Camera.CameraInfo.CAMERA_FACING_FRONT) {
            (360 - (info.orientation + degrees) % 360) % 360 // the preview is mirrored
        } else {
            (info.orientation - degrees + 360) % 360
        }
    }

    /** Keeps the camera's aspect ratio inside the space there is. */
    private fun fitPreview(width: Int, height: Int) {
        val box = preview.parent as View
        if (box.width == 0 || box.height == 0) return
        val scale = minOf(box.width.toFloat() / width, box.height.toFloat() / height)
        preview.layoutParams = FrameLayout.LayoutParams(
            (width * scale).toInt(), (height * scale).toInt(), android.view.Gravity.CENTER,
        )
    }

    companion object {
        /** Activity result extra: the scanned text (it holds the pairing code; it never leaves the app). */
        const val EXTRA_TEXT = "qr_text"
        private const val KEY_FACING = "facing"
        private const val TARGET_PIXELS = 1280 * 720
        private const val REFOCUS_MS = 2_000L
        private const val JOIN_MS = 2_000L
        private val FOCUS_MODES = listOf(
            Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE,
            Camera.Parameters.FOCUS_MODE_CONTINUOUS_VIDEO,
            Camera.Parameters.FOCUS_MODE_AUTO,
            Camera.Parameters.FOCUS_MODE_MACRO,
        )
    }
}
