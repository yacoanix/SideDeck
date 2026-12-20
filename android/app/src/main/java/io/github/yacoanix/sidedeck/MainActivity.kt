package io.github.yacoanix.sidedeck

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.net.http.SslCertificate
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.TextView
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream

/**
 * Fullscreen immersive WebView showing the panel served by the PC app: on loopback in USB mode
 * (`adb reverse tcp:PORT tcp:PORT`) or over TLS in Wi-Fi mode, where the PC's certificate is pinned by its
 * SHA-256 fingerprint. The WebView is locked to the single origin of the current mode.
 */
class MainActivity : Activity() {
    private lateinit var web: WebView
    private lateinit var waiting: View
    private lateinit var waitingTitle: TextView
    private lateinit var waitingHint: TextView
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var prefs: Prefs

    /** What the WebView was last told to load: `usb:<port>`, `wifi:<host>:<port>` or `setup`. */
    private var loadedKey = ""

    /** The PC the current page belongs to in Wi-Fi mode; null while the loopback panel is shown. */
    private var currentWifi: PairedPc? = null

    /** USB mode only: the last attempt used the Wi-Fi pairing as a fallback. */
    private var fallbackWifi = false

    /** URL of the page being shown, readable from the bridge thread. Only panel origins are ever loaded. */
    @Volatile
    private var pageUrl: String? = null
    private var failed = false
    private var retryDelay = RETRY_MIN_MS
    private var retryPending = false
    private val retry = Runnable {
        retryPending = false
        // USB mode with a Wi-Fi pairing: alternate between the cable and Wi-Fi on every failed attempt.
        if (prefs.mode == Prefs.MODE_USB && prefs.autoFallback && prefs.wifi != null) {
            fallbackWifi = !fallbackWifi
        }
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
        waitingTitle = findViewById(R.id.waiting_title)
        waitingHint = findViewById(R.id.waiting_hint)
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
        if (loadedKey != desiredKey()) {
            loadPanel() // the mode, port or pairing changed in the settings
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

    /** The Wi-Fi pairing the next load should use, or null for the loopback panel. */
    private fun wifiTarget(): PairedPc? {
        val wifi = prefs.wifi
        return when {
            prefs.mode == Prefs.MODE_WIFI -> wifi
            prefs.autoFallback && fallbackWifi -> wifi
            else -> null
        }
    }

    private fun desiredKey(): String {
        if (prefs.mode == Prefs.MODE_WIFI && prefs.wifi == null) return KEY_SETUP
        val wifi = wifiTarget()
        return if (wifi != null) "wifi:${wifi.host}:${wifi.port}:${wifi.fingerprint}" else "usb:${prefs.port}"
    }

    private fun loadPanel() {
        failed = false
        loadedKey = desiredKey()
        currentWifi = wifiTarget()
        pageUrl = null
        if (loadedKey == KEY_SETUP) {
            // Wi-Fi mode without a pairing: nothing to load, tell the user what to do.
            web.loadUrl("about:blank")
            showWaiting(R.string.waiting_wifi_setup_title, R.string.waiting_wifi_setup_hint)
            return
        }
        showWaiting(R.string.waiting_title, if (currentWifi != null) R.string.waiting_wifi_hint else R.string.waiting_hint)
        val wifi = currentWifi
        web.loadUrl(if (wifi != null) PanelOrigin.wifiUrl(wifi.host, wifi.port) else PanelOrigin.url(prefs.port))
    }

    private fun showWaiting(title: Int = R.string.waiting_title, hint: Int = R.string.waiting_hint) {
        waitingTitle.setText(title)
        waitingHint.setText(hint)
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

    /** DER bytes of the certificate behind an SSL error (the accessor differs before Android 10). */
    @Suppress("DEPRECATION")
    private fun certificateBytes(cert: SslCertificate?): ByteArray? {
        if (cert == null) return null
        return if (Build.VERSION.SDK_INT >= 29) {
            cert.x509Certificate?.encoded
        } else {
            SslCertificate.saveState(cert).getByteArray("x509-certificate")
        }
    }

    private fun isPanelUrl(url: android.net.Uri?): Boolean {
        if (url == null) return false
        val wifi = currentWifi
        return if (wifi != null) {
            PanelOrigin.isAllowedWifi(url.scheme, url.host, url.port, wifi.host, wifi.port)
        } else {
            loadedKey != KEY_SETUP && PanelOrigin.isAllowed(url.scheme, url.host, url.port, prefs.port)
        }
    }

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
            pageUrl = url
        }

        /**
         * The PC's certificate is self-signed, so the WebView always reports an error. It is waved through
         * only when the certificate is exactly the paired one and the host is the paired host; any other
         * certificate (another PC, a man in the middle, a regenerated certificate) is refused.
         */
        @SuppressLint("WebViewClientOnReceivedSslError") // proceeds only for the pinned certificate
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            val wifi = currentWifi
            val der = certificateBytes(error.certificate)
            val host = android.net.Uri.parse(error.url).host
            val pinned = wifi != null && der != null && host.equals(wifi.host, ignoreCase = true) &&
                Fingerprint.toHex(Fingerprint.sha256(der)) == wifi.fingerprint
            if (pinned) {
                handler.proceed()
            } else {
                handler.cancel()
                showWaiting(R.string.waiting_cert_title, R.string.waiting_cert_hint)
                failed = true
                if (!isFinishing) scheduleRetry()
            }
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
        /**
         * The Wi-Fi token, only for the pinned https origin (checked on every call) and empty over USB, so the
         * panel does not have to be paired again in the browser and the token is never handed to another origin.
         */
        @JavascriptInterface
        fun getToken(): String {
            val wifi = currentWifi ?: return ""
            val url = pageUrl?.let(android.net.Uri::parse) ?: return ""
            if (!PanelOrigin.isAllowedWifi(url.scheme, url.host, url.port, wifi.host, wifi.port)) return ""
            return prefs.wifi?.takeIf { it.fingerprint == wifi.fingerprint }?.token ?: ""
        }

        /** The PC refused the token (device revoked): forget it so the pairing screen can be run again. */
        @JavascriptInterface
        fun tokenRejected() {
            val url = pageUrl?.let(android.net.Uri::parse) ?: return
            val wifi = currentWifi ?: return
            if (!PanelOrigin.isAllowedWifi(url.scheme, url.host, url.port, wifi.host, wifi.port)) return
            val stored = prefs.wifi ?: return
            if (stored.host == wifi.host && stored.fingerprint == wifi.fingerprint) {
                prefs.wifi = null
            }
        }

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
        const val KEY_SETUP = "setup"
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
