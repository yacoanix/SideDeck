package io.github.yacoanix.sidedeck

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.app.KeyguardManager
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.http.SslCertificate
import android.net.http.SslError
import android.os.BatteryManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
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
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream

/**
 * Fullscreen immersive WebView showing the panel served by the PC app, always over TLS: on loopback in USB mode
 * (`adb reverse tcp:PORT tcp:PORT`) or on the PC's address in Wi-Fi mode. In both modes the PC's certificate is
 * pinned by its SHA-256 fingerprint (learned at pairing) and the WebView is locked to that single origin. Without a
 * pinned fingerprint nothing is loaded: another app could be listening on the loopback port. The device token
 * lives in native storage and is handed to the page only through the bridge, only on the pinned origin.
 */
class MainActivity : Activity() {
    private lateinit var web: WebView
    private lateinit var waiting: View
    private lateinit var waitingTitle: TextView
    private lateinit var waitingHint: TextView
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var prefs: Prefs

    private lateinit var pairButton: View

    /** Draws less often when the charger cannot keep up (see [PowerSaver]); the setting can turn it off. */
    private val saver = PowerSaver()
    private var saving = false
    private var boosted = false
    private val checkPower = object : Runnable {
        override fun run() {
            updatePowerSaving()
            handler.postDelayed(this, PowerSaver.SAMPLE_MS)
        }
    }

    /** Full display rate while a finger or a page is moving, [frameRate] the rest of the time. */
    private val frameBoost = FrameBoost(
        object : FrameBoost.Timer {
            override fun schedule(task: Runnable, delayMs: Long) {
                handler.postDelayed(task, delayMs)
            }

            override fun cancel(task: Runnable) {
                handler.removeCallbacks(task)
            }
        },
    ) { on ->
        boosted = on
        applyFrameRate(frameRate())
    }

    /** What the WebView was last told to load: `usb:...`, `wifi:...` or `setup`. */
    private var loadedKey = ""

    /** Immutable (target, page URL) pair swapped atomically, so the bridge thread never sees a mixed state. */
    private class PageState(val target: PanelTarget?, val url: String?)

    /** The pinned PC (null while nothing is paired) and the URL being shown. Written on the UI thread only. */
    @Volatile
    private var page = PageState(null, null)
    private val target: PanelTarget? get() = page.target

    /** USB mode only: the last attempt used the Wi-Fi pairing as a fallback. */
    private var fallbackWifi = false

    /** The panel asked the device to sleep (PC locked): the backlight is dimmed meanwhile. */
    private var panelAsleep = false
    private var resumed = false

    /** The last lock state the panel reported, kept across a lost connection. */
    private var pcLocked = false

    /** This page reports the lock itself, so the screen flags (older PCs) no longer say anything about it. */
    private var panelReportsLock = false

    private var pausedAt = 0L

    /** The screen is being woken after an unlock: the activity is allowed over a swipe lock meanwhile. */
    private var waking = false
    private val wake = Runnable { wakeForUnlock() }
    private val endWake = Runnable { finishWaking() }

    private var failed = false
    private var retryDelay = RETRY_MIN_MS
    private var retryPending = false
    private val retry = Runnable {
        retryPending = false
        // USB mode paired both ways: alternate between the cable and Wi-Fi on every failed attempt.
        if (prefs.mode == Prefs.MODE_USB && prefs.autoFallback && prefs.wifi != null && prefs.usb != null) {
            fallbackWifi = !fallbackWifi
        }
        loadPanel()
    }

    private val openSettings = Runnable { startActivity(Intent(this, SettingsActivity::class.java)) }

    private var shiftIndex = 0
    private val shift = object : Runnable {
        override fun run() {
            shiftIndex++
            handler.postDelayed(this, applyShift())
        }
    }

    /** Moves the waiting screen to the current position (whole physical pixels) and returns the step delay. */
    private fun applyShift(): Long {
        val path = PixelShift.path(PixelShift.radius(resources.displayMetrics.density))
        shiftIndex %= path.size
        val (x, y) = path[shiftIndex]
        waiting.translationX = x.toFloat()
        waiting.translationY = y.toFloat()
        return PixelShift.CYCLE_MS / path.size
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
        pairButton = findViewById(R.id.waiting_pair)
        findViewById<View>(R.id.open_settings).setOnClickListener { openSettings.run() }
        pairButton.setOnClickListener {
            startActivity(
                Intent(this, WifiSetupActivity::class.java)
                    .putExtra(WifiSetupActivity.EXTRA_USB, prefs.mode == Prefs.MODE_USB),
            )
        }
        if (Build.VERSION.SDK_INT >= 28) {
            window.attributes.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }

        // The WebView costs roughly a fixed amount of CPU per rendered frame on weak SoCs, whatever the page draws.
        // Asking for a lower render rate makes the system throttle our vsync (also on 60 Hz-only displays).
        // This also limits the panel's own animation loop, whatever its cap. [frameBoost] lifts it while pages move.
        applyFrameRate(frameRate())

        WebView.setWebContentsDebuggingEnabled(applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0)
        web.settings.apply {
            javaScriptEnabled = true // the panel is a JS app
            domStorageEnabled = false // nothing is persisted by the page; the token is native only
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

        // Older versions kept the USB token in the WebView's localStorage, readable by whatever page the
        // loopback port served. It is wiped (not migrated: reading it would mean loading an unpinned page) and
        // the tablet has to be paired again.
        if (!prefs.legacyWebDataCleared) {
            WebStorage.getInstance().deleteAllData()
            prefs.legacyWebDataCleared = true
        }
        loadPanel()
        askOledOnFirstRun()
        PanelWakeService.onUnlocked = wake
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        applyBrightness()
        hideSystemUi()
        handler.removeCallbacks(shift)
        handler.postDelayed(shift, applyShift())
        handler.removeCallbacks(checkPower)
        checkPower.run() // also picks up a change of the setting
        panelScript("resume()")
        if (waking) {
            dismissKeyguard()
        } else if (powerManager().isInteractive && !keyguardManager().isKeyguardLocked) {
            PanelWakeService.stop() // the user (or the system) brought the panel back: nothing to wait for
        }
        if (loadedKey != desiredKey()) {
            loadPanel() // the mode, port or pairing changed in the settings
        } else if (failed) {
            retryNow()
        }
    }

    override fun onPause() {
        handler.removeCallbacks(shift)
        handler.removeCallbacks(checkPower)
        handler.removeCallbacks(retry)
        handler.removeCallbacks(openSettings)
        frameBoost.reset()
        retryPending = false
        resumed = false
        applyBrightness()
        pausedAt = SystemClock.elapsedRealtime()
        super.onPause()
    }

    /**
     * The screen went off with the panel in front: in Wi-Fi mode only the app can turn it on again, so it
     * starts listening for the PC and the page drops its own connection. See [PanelWakeService].
     */
    override fun onStop() {
        super.onStop()
        if (PanelWakeService.isRunning) {
            panelScript("suspend()")
            return
        }
        val listen = ListenPolicy.shouldStart(
            enabled = prefs.wakeOnUnlock,
            wifiTarget = target?.usb == false,
            interactive = powerManager().isInteractive,
            leaving = isFinishing || isChangingConfigurations,
            sincePauseMs = SystemClock.elapsedRealtime() - pausedAt,
        )
        if (listen && PanelWakeService.start(this, pcLocked)) panelScript("suspend()")
    }

    override fun onDestroy() {
        PanelWakeService.onUnlocked = null
        PanelWakeService.stop() // without this activity there is nothing to bring to the front
        handler.removeCallbacksAndMessages(null)
        web.removeJavascriptInterface("SideDeck")
        web.destroy()
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) hideSystemUi()
    }

    private fun powerManager() = getSystemService(POWER_SERVICE) as PowerManager

    private fun keyguardManager() = getSystemService(KEYGUARD_SERVICE) as KeyguardManager

    /** `window.SideDeckPanel.<call>` on the panel page; nothing on a page (older PCs) that lacks the function. */
    private fun panelScript(call: String) {
        if (!isPanelUrl(android.net.Uri.parse(web.url ?: return))) return
        val name = call.substringBefore('(')
        web.evaluateJavascript("window.SideDeckPanel&&window.SideDeckPanel.$name&&window.SideDeckPanel.$call", null)
    }

    private fun frameRate() = when {
        boosted -> FULL_FRAME_RATE
        saving -> SAVING_FRAME_RATE
        else -> MAX_FRAME_RATE
    }

    /** Reads the battery and, when the answer changes, tells the window and the page. Never the brightness. */
    private fun updatePowerSaving() {
        val on = saver.add(readBattery() ?: return) && prefs.powerSaving
        if (on == saving) return
        saving = on
        Log.i("SideDeckPower", "power saving ${if (on) "on" else "off"}")
        applyFrameRate(frameRate())
        panelScript("setPowerSaving($on)")
    }

    private fun readBattery(): BatteryReading? {
        // The last battery broadcast is sticky: no receiver stays registered.
        val state = registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return null
        val level = state.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = state.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        if (level < 0 || scale <= 0) return null
        val current = (getSystemService(BATTERY_SERVICE) as BatteryManager)
            .getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW)
        return BatteryReading(
            timeMs = SystemClock.elapsedRealtime(),
            plugged = state.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0),
            percent = level * 100 / scale,
            full = state.getIntExtra(BatteryManager.EXTRA_STATUS, -1) == BatteryManager.BATTERY_STATUS_FULL,
            currentRaw = current.takeIf { it != Int.MIN_VALUE },
        )
    }

    /**
     * The PC was unlocked while the screen was off; the service is lighting it. A swipe lock is removed; a
     * PIN, pattern or password is left to Android: the panel is never shown over it.
     */
    private fun wakeForUnlock() {
        if (isDestroyed || keyguardManager().isKeyguardSecure) return
        if (!keyguardManager().isKeyguardLocked) return
        waking = true
        allowOverKeyguard(true)
        handler.removeCallbacks(endWake)
        handler.postDelayed(endWake, WAKE_TIMEOUT_MS)
        if (resumed) dismissKeyguard()
    }

    /** Needs the activity to be visible: called once resumed. */
    private fun dismissKeyguard() {
        keyguardManager().requestDismissKeyguard(
            this,
            object : KeyguardManager.KeyguardDismissCallback() {
                override fun onDismissSucceeded() {
                    finishWaking()
                    PanelWakeService.stop()
                }

                override fun onDismissError() = finishWaking()

                override fun onDismissCancelled() = finishWaking()
            },
        )
    }

    private fun finishWaking() {
        if (!waking) return
        waking = false
        handler.removeCallbacks(endWake)
        allowOverKeyguard(false)
    }

    /** Only ever on while waking over a swipe lock. */
    @Suppress("DEPRECATION")
    private fun allowOverKeyguard(allow: Boolean) {
        if (Build.VERSION.SDK_INT >= 27) {
            // In this order: showing over the keyguard is what makes the system look, and it lights the
            // screen only if the activity already asks for it.
            setTurnScreenOn(allow)
            setShowWhenLocked(allow)
        } else {
            val flags = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
            if (allow) window.addFlags(flags) else window.clearFlags(flags)
        }
    }

    @Deprecated("Back opens the settings: the panel is the whole UI")
    @Suppress("OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        openSettings.run()
    }

    /**
     * Any touch lifts the frame-rate cap before the page sees it, so a drag is smooth from its first move.
     * Holding three fingers for two seconds opens the settings (there is no visible chrome).
     */
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> frameBoost.touchStarted()
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> frameBoost.touchEnded()
        }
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

    /**
     * The pinned PC the next load should use, or null when there is none. USB mode uses the USB pairing and, when
     * allowed, alternates with the Wi-Fi pairing after a failed attempt (or uses it when there is no USB pairing).
     */
    private fun pickTarget(): PanelTarget? {
        val wifi = prefs.wifi?.let { PanelTarget.wifi(it.host, it.port, it.fingerprint, it.token) }
        if (prefs.mode == Prefs.MODE_WIFI) return wifi
        val usb = prefs.usb?.let { PanelTarget.usb(prefs.port, it.fingerprint, it.token) }
        return if (prefs.autoFallback && wifi != null && (usb == null || fallbackWifi)) wifi else usb
    }

    private fun desiredKey(): String {
        val t = pickTarget() ?: return KEY_SETUP
        return "${if (t.usb) "usb" else "wifi"}:${t.host}:${t.port}:${t.fingerprint}"
    }

    private fun loadPanel() {
        failed = false
        loadedKey = desiredKey()
        val t = pickTarget()
        page = PageState(t, null)
        if (t == null) {
            // Nothing is paired, so no certificate is pinned: load nothing and ask for a pairing natively.
            web.loadUrl("about:blank")
            val usb = prefs.mode == Prefs.MODE_USB
            showWaiting(
                if (usb) R.string.waiting_usb_setup_title else R.string.waiting_wifi_setup_title,
                if (usb) R.string.waiting_usb_setup_hint else R.string.waiting_wifi_setup_hint,
            )
            pairButton.visibility = View.VISIBLE
            return
        }
        showWaiting(R.string.waiting_title, if (t.usb) R.string.waiting_hint else R.string.waiting_wifi_hint)
        web.loadUrl(t.url)
    }

    private fun showWaiting(title: Int = R.string.waiting_title, hint: Int = R.string.waiting_hint) {
        forgetPageScreenState()
        waitingTitle.setText(title)
        waitingHint.setText(hint)
        waiting.visibility = View.VISIBLE
        pairButton.visibility = View.GONE
        web.visibility = View.INVISIBLE
        applyBrightness()
    }

    /** What a page asked of the screen ends with it: the next one decides again. Runs on the UI thread. */
    private fun forgetPageScreenState() {
        panelAsleep = false
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        applyBrightness()
    }

    /** Must run on the UI thread. Zero means no preference: the display's own rate. */
    private fun applyFrameRate(rate: Float) {
        val attrs = window.attributes
        if (attrs.preferredRefreshRate != rate) {
            attrs.preferredRefreshRate = rate
            window.attributes = attrs
        }
    }

    /** Must run on the UI thread. */
    private fun applyBrightness() {
        val level =
            ScreenBrightness.target(panelAsleep, web.visibility == View.VISIBLE, resumed, prefs.panelBrightness)
        val attrs = window.attributes
        if (attrs.screenBrightness != level) {
            attrs.screenBrightness = level
            window.attributes = attrs
        }
    }

    private fun showPanel() {
        web.visibility = View.VISIBLE
        waiting.visibility = View.GONE
        applyBrightness()
        askForNotificationsOnce()
    }

    /**
     * Waking the tablet over Wi-Fi needs notifications to be allowed (some systems, Samsung's among them, do
     * not let an app without them light the screen), so it is explained and asked for the first time the
     * Wi-Fi panel is shown. Later it is the business of the settings screen.
     */
    private fun askForNotificationsOnce() {
        if (Build.VERSION.SDK_INT < 33 || target?.usb != false) return
        if (!prefs.wakeOnUnlock || prefs.notificationsAsked || prefs.oled == null) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        prefs.notificationsAsked = true
        AlertDialog.Builder(this)
            .setTitle(R.string.wake_switch)
            .setMessage(R.string.wake_permission)
            .setPositiveButton(R.string.ok) { _, _ ->
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
            }
            .show()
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
        val t = target ?: return false
        return url != null && t.allows(url.scheme, url.host, url.port)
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
            page = PageState(page.target, url)
            panelReportsLock = false
            forgetPageScreenState() // also covers a reload started by the page itself
        }

        /**
         * The PC's certificate is self-signed, so the WebView always reports an error. It is waved through
         * only when the request is for the paired origin and the certificate is exactly the pinned one; any other
         * certificate (another app on the loopback port, another PC, a man in the middle, a regenerated
         * certificate) is refused.
         */
        @SuppressLint("WebViewClientOnReceivedSslError") // proceeds only for the pinned certificate
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            val t = target
            val der = certificateBytes(error.certificate)
            val pinned = t != null && isPanelUrl(android.net.Uri.parse(error.url)) && t.pins(der)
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
            // The about:blank load of the unpaired state (or a stale one) must never reveal the blank WebView.
            if (!PanelOrigin.shouldShowPanel(page.target != null, failed, url)) return
            retryDelay = RETRY_MIN_MS
            showPanel()
            if (saving) panelScript("setPowerSaving(true)")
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

    /** `window.SideDeck`: the token, the rejected-token notice, the screen flags, brightness and frame rate. */
    private inner class Bridge {
        /** The target when the main frame is the pinned origin (checked on every call), else null. */
        private fun pinnedTarget(): PanelTarget? {
            val snapshot = page
            val t = snapshot.target ?: return null
            val url = snapshot.url?.let(android.net.Uri::parse) ?: return null
            return t.takeIf { it.allows(url.scheme, url.host, url.port) }
        }

        /**
         * The device token, only while the page is the pinned https origin, in both modes; empty for anything else.
         * The panel keeps it in memory only.
         */
        @JavascriptInterface
        fun getToken(): String = pinnedTarget()?.token ?: ""

        /** The PC refused the token (device revoked): forget it and ask for a new pairing natively. */
        @JavascriptInterface
        fun tokenRejected() {
            val t = pinnedTarget() ?: return
            if (t.usb) {
                if (prefs.usb?.fingerprint == t.fingerprint) prefs.usb = null
            } else {
                val stored = prefs.wifi
                if (stored != null && stored.host == t.host && stored.fingerprint == t.fingerprint) prefs.wifi = null
            }
            runOnUiThread { loadPanel() }
        }

        /** True keeps the screen on; false lets it sleep and dims it (the PC is locked). */
        @JavascriptInterface
        fun setScreenOn(on: Boolean) = onPanel {
            if (!panelReportsLock) pcLocked = !on
            setScreen(keepOn = on, asleep = !on)
        }

        /** The PC said whether it is locked. */
        @JavascriptInterface
        fun setPcLocked(locked: Boolean) = onPanel {
            panelReportsLock = true
            pcLocked = locked
        }

        /** Keeps the screen on or lets the device's timeout decide, without dimming (no PC for a long time). */
        @JavascriptInterface
        fun setKeepAwake(on: Boolean) = onPanel { setScreen(keepOn = on, asleep = false) }

        /** Brightness chosen on the PC in percent, negative for the device's own; kept for the native screens. */
        @JavascriptInterface
        fun setBrightness(percent: Int) {
            if (pinnedTarget() == null) return
            runOnUiThread {
                prefs.panelBrightness = ScreenBrightness.percent(percent)
                applyBrightness()
            }
        }

        /** True while the panel slides to another page, so it is drawn at the display's full rate. */
        @JavascriptInterface
        fun setSmoothMotion(on: Boolean) = onPanel { if (resumed) frameBoost.slide(on) }

        private fun onPanel(run: () -> Unit) {
            runOnUiThread {
                if (isPanelUrl(android.net.Uri.parse(web.url ?: return@runOnUiThread))) run()
            }
        }

        private fun setScreen(keepOn: Boolean, asleep: Boolean) {
            if (keepOn) {
                window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
            panelAsleep = asleep
            applyBrightness()
        }
    }

    private companion object {
        const val KEY_SETUP = "setup"
        const val MAX_FRAME_RATE = 20f
        const val SAVING_FRAME_RATE = 10f
        const val FULL_FRAME_RATE = 0f
        const val RETRY_MIN_MS = 1_000L
        const val RETRY_MAX_MS = 15_000L
        const val LONG_PRESS_MS = 2_000L
        const val WAKE_TIMEOUT_MS = 8_000L
    }
}
