package io.github.yacoanix.sidedeck

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream

/**
 * Fullscreen immersive WebView showing the panel served by the PC app on loopback
 * (`adb reverse tcp:PORT tcp:PORT`). The WebView is locked to that single origin.
 */
class MainActivity : Activity() {
    private lateinit var web: WebView
    private lateinit var waiting: View
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var prefs: Prefs

    private var loadedPort = 0
    private var failed = false
    private var retryDelay = RETRY_MIN_MS
    private var retryPending = false
    private val retry = Runnable {
        retryPending = false
        loadPanel()
    }

    private val openSettings = Runnable { startActivity(Intent(this, SettingsActivity::class.java)) }

    private var shiftIndex = 0
    private val shift = object : Runnable {
        override fun run() {
            shiftIndex = (shiftIndex + 1) % SHIFTS.size
            val density = resources.displayMetrics.density
            waiting.translationX = SHIFTS[shiftIndex][0] * density
            waiting.translationY = SHIFTS[shiftIndex][1] * density
            handler.postDelayed(this, SHIFT_INTERVAL_MS)
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        setContentView(R.layout.activity_main)
        web = findViewById(R.id.web)
        waiting = findViewById(R.id.waiting)
        findViewById<View>(R.id.open_settings).setOnClickListener { openSettings.run() }
        if (Build.VERSION.SDK_INT >= 28) {
            window.attributes.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }

        WebView.setWebContentsDebuggingEnabled(applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0)
        web.settings.apply {
            javaScriptEnabled = true // the panel is a JS app
            domStorageEnabled = true // localStorage holds the pairing token
            allowFileAccess = false
            allowContentAccess = false
            @Suppress("DEPRECATION")
            allowFileAccessFromFileURLs = false
            @Suppress("DEPRECATION")
            allowUniversalAccessFromFileURLs = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            safeBrowsingEnabled = true
            setGeolocationEnabled(false)
            setSupportZoom(false)
            builtInZoomControls = false
            mediaPlaybackRequiresUserGesture = true
        }
        web.setBackgroundColor(0xFF000000.toInt())
        web.isHapticFeedbackEnabled = false
        web.setOnLongClickListener { true }
        web.webViewClient = PanelClient()
        // Minimal bridge, honoured only while the page is the panel origin (checked on every call).
        web.addJavascriptInterface(Bridge(), "SideDeck")

        loadPanel()
        askOledOnFirstRun()
    }

    override fun onResume() {
        super.onResume()
        hideSystemUi()
        handler.removeCallbacks(shift)
        handler.postDelayed(shift, SHIFT_INTERVAL_MS)
        if (loadedPort != prefs.port) {
            loadPanel() // the port changed in the settings
        } else if (failed) {
            retryNow()
        }
    }

    override fun onPause() {
        handler.removeCallbacks(shift)
        handler.removeCallbacks(retry)
        handler.removeCallbacks(openSettings)
        retryPending = false
        super.onPause()
    }

    override fun onDestroy() {
        handler.removeCallbacksAndMessages(null)
        web.removeJavascriptInterface("SideDeck")
        web.destroy()
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemUi()
    }

    @Deprecated("Back opens the settings: the panel is the whole UI")
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        openSettings.run()
    }

    /** Holding three fingers for two seconds opens the settings (there is no visible chrome). */
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_DOWN -> {
                handler.removeCallbacks(openSettings)
                if (ev.pointerCount == 3) handler.postDelayed(openSettings, LONG_PRESS_MS)
            }
            MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL ->
                handler.removeCallbacks(openSettings)
        }
        return super.dispatchTouchEvent(ev)
    }

    @Suppress("DEPRECATION")
    private fun hideSystemUi() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.let {
                it.hide(android.view.WindowInsets.Type.systemBars())
                it.systemBarsBehavior =
                    android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                View.SYSTEM_UI_FLAG_FULLSCREEN or
                View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
        }
    }

    private fun loadPanel() {
        loadedPort = prefs.port
        failed = false
        web.loadUrl(PanelOrigin.url(loadedPort))
    }

    private fun showWaiting() {
        waiting.visibility = View.VISIBLE
        web.visibility = View.INVISIBLE
    }

    private fun showPanel() {
        web.visibility = View.VISIBLE
        waiting.visibility = View.GONE
    }

    private fun retryNow() {
        handler.removeCallbacks(retry)
        retryPending = false
        loadPanel()
    }

    private fun scheduleRetry() {
        if (retryPending) return
        retryPending = true
        handler.postDelayed(retry, retryDelay)
        retryDelay = (retryDelay * 2).coerceAtMost(RETRY_MAX_MS)
    }

    private fun onMainFrameFailed() {
        failed = true
        showWaiting()
        if (!isFinishing) scheduleRetry()
    }

    private fun isPanelUrl(url: android.net.Uri?): Boolean =
        url != null && PanelOrigin.isAllowed(url.scheme, url.host, url.port, prefs.port)

    private fun askOledOnFirstRun() {
        if (prefs.oled != null) return
        AlertDialog.Builder(this)
            .setTitle(R.string.oled_title)
            .setMessage(R.string.oled_question)
            .setCancelable(false)
            .setPositiveButton(R.string.oled_yes) { _, _ ->
                prefs.oled = Prefs.OLED_YES
                AlertDialog.Builder(this)
                    .setTitle(R.string.oled_warning_title)
                    .setMessage(R.string.oled_warning)
                    .setPositiveButton(R.string.ok, null)
                    .show()
            }
            .setNegativeButton(R.string.oled_no) { _, _ -> prefs.oled = Prefs.OLED_NO }
            .setNeutralButton(R.string.oled_unsure) { _, _ -> prefs.oled = Prefs.OLED_UNSURE }
            .show()
    }

    private inner class PanelClient : WebViewClient() {
        // Every navigation outside the panel origin is blocked (nothing is opened externally).
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
            !isPanelUrl(request.url)

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
            if (isPanelUrl(request.url)) {
                null
            } else {
                WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
            }

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
            failed = false
        }

        override fun onPageFinished(view: WebView, url: String?) {
            if (failed) return
            retryDelay = RETRY_MIN_MS
            showPanel()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) onMainFrameFailed()
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) {
            if (request.isForMainFrame && errorResponse.statusCode >= 400) onMainFrameFailed()
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            recreate()
            return true
        }
    }

    /** `window.SideDeck.setScreenOn(bool)`: the panel asks to keep the screen on only while it is shown. */
    private inner class Bridge {
        @JavascriptInterface
        fun setScreenOn(on: Boolean) {
            runOnUiThread {
                if (!isPanelUrl(android.net.Uri.parse(web.url ?: return@runOnUiThread))) return@runOnUiThread
                if (on) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }
        }
    }

    private companion object {
        const val RETRY_MIN_MS = 1_000L
        const val RETRY_MAX_MS = 15_000L
        const val LONG_PRESS_MS = 2_000L
        const val SHIFT_INTERVAL_MS = 60_000L
        val SHIFTS = arrayOf(
            intArrayOf(0, 0), intArrayOf(3, 0), intArrayOf(3, 3), intArrayOf(0, 3), intArrayOf(-3, 3),
            intArrayOf(-3, 0), intArrayOf(-3, -3), intArrayOf(0, -3), intArrayOf(3, -3),
        )
    }
}
