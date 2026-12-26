package io.github.yacoanix.sidedeck

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/**
 * Pairing screen, native on purpose: the code is never typed into a page. Wi-Fi: find the PC (UDP discovery or a
 * typed address), show the fingerprint of its certificate so the user can compare it with the editor, then pair
 * with the six-digit code and its four-character tag over TLS. USB ([EXTRA_USB]): the same, against the loopback port reached through
 * `adb reverse`, without the search. The tag authenticates the PC: it is derived from the code and the certificate,
 * so it is checked before the code is sent, and the code only travels over a connection pinned to that exact
 * certificate. From then on it is the only certificate the tablet will load.
 *
 * "Scan QR" is the other way, on both screens: the QR shown by the PC already holds the ports, the addresses, the
 * code and the whole fingerprint, so the certificate is pinned before the first connection, nothing has to be
 * compared by eye and one scan pairs every channel that works (see [QrPairing]).
 */
class WifiSetupActivity : Activity() {
    private lateinit var prefs: Prefs
    private lateinit var searchStatus: TextView
    private lateinit var results: LinearLayout
    private lateinit var search: Button
    private lateinit var pairSection: View
    private lateinit var target: TextView
    private lateinit var fingerprintView: TextView
    private lateinit var pairStatus: TextView
    private lateinit var pairButton: Button

    /** Pairing over the cable: the PC is the loopback port, there is nothing to search for. */
    private var usb = false

    /** The PC being paired and the certificate fingerprint the user was shown. */
    private var host = ""
    private var port = 0
    private var shown: ByteArray? = null

    /** Fingerprint announced by discovery for this PC, to cross-check with the certificate actually served. */
    private var announced: String? = null

    @Volatile
    private var closed = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        setContentView(R.layout.activity_wifi)
        searchStatus = findViewById(R.id.search_status)
        results = findViewById(R.id.results)
        search = findViewById(R.id.search)
        pairSection = findViewById(R.id.pair_section)
        target = findViewById(R.id.target)
        fingerprintView = findViewById(R.id.fingerprint)
        pairStatus = findViewById(R.id.pair_status)
        pairButton = findViewById(R.id.pair)
        findViewById<EditText>(R.id.device_name).setText(Build.MODEL ?: "Tablet")
        usb = intent.getBooleanExtra(EXTRA_USB, false)

        search.setOnClickListener { startSearch() }
        findViewById<Button>(R.id.scan_qr).setOnClickListener { scanTapped() }
        findViewById<Button>(R.id.manual_use).setOnClickListener {
            val parsed = PanelOrigin.parseHostPort(findViewById<EditText>(R.id.manual).text.toString())
            if (parsed == null) {
                Toast.makeText(this, R.string.wifi_address_invalid, Toast.LENGTH_LONG).show()
            } else {
                select(parsed.first, parsed.second, null)
            }
        }
        pairButton.setOnClickListener { pair() }
        findViewById<Button>(R.id.close).setOnClickListener { finish() }
        if (usb) {
            findViewById<TextView>(R.id.title).setText(R.string.usb_title)
            findViewById<TextView>(R.id.intro).setText(R.string.usb_intro)
            findViewById<View>(R.id.discover_section).visibility = View.GONE
            select(USB_HOST, prefs.port, null)
        }
    }

    override fun onDestroy() {
        closed = true
        super.onDestroy()
    }

    private fun ui(block: () -> Unit) {
        runOnUiThread { if (!closed) block() }
    }

    private fun scanTapped() {
        val hasCamera = packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
        val granted = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
        apply(CameraAccess.onTap(hasCamera, granted))
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (requestCode != REQUEST_CAMERA) return
        apply(
            CameraAccess.afterRequest(
                grantResults.isNotEmpty(),
                grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED,
                shouldShowRequestPermissionRationale(Manifest.permission.CAMERA),
            ),
        )
    }

    /** Scans, asks, or says why not and leaves the code flow on screen. */
    private fun apply(access: CameraAccess) {
        when (access) {
            CameraAccess.GRANTED -> {
                scanMessage("")
                @Suppress("DEPRECATION") // The replacement is AndroidX.
                startActivityForResult(Intent(this, QrScanActivity::class.java), REQUEST_SCAN)
            }
            CameraAccess.ASK -> requestPermissions(arrayOf(Manifest.permission.CAMERA), REQUEST_CAMERA)
            CameraAccess.NO_CAMERA -> scanMessage(getString(R.string.scan_no_camera))
            CameraAccess.DENIED -> scanMessage(getString(R.string.scan_denied))
            CameraAccess.DENIED_FOREVER -> scanMessage(getString(R.string.scan_denied_forever))
        }
    }

    private fun scanMessage(text: String) {
        findViewById<TextView>(R.id.scan_message).text = text
    }

    @Deprecated("The replacement is AndroidX.")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode != REQUEST_SCAN || resultCode != RESULT_OK) return
        val text = data?.getStringExtra(QrScanActivity.EXTRA_TEXT) ?: return
        when (val result = QrPayload.parse(text)) {
            is QrResult.Valid -> pairFromQr(result.payload)
            QrResult.NewerVersion -> scanMessage(getString(R.string.scan_newer))
            QrResult.NotSideDeck -> scanMessage(getString(R.string.scan_not_sidedeck))
            QrResult.Malformed -> scanMessage(getString(R.string.scan_malformed))
        }
    }

    /** Looks for the PC in the QR over every channel. Nothing is sent yet. */
    private fun pairFromQr(payload: QrPayload) {
        val button = findViewById<Button>(R.id.scan_qr)
        // The typed-code section is put back as it was if the scan does not end in a pairing.
        val typed = pairSection.visibility
        val done = { message: String ->
            button.isEnabled = true
            pairSection.visibility = typed
            scanMessage(message)
        }
        button.isEnabled = false
        pairSection.visibility = View.GONE
        scanMessage(getString(R.string.scan_checking))
        Thread {
            val reach = QrPairing.probe(payload) { host, port ->
                WifiPairing.fetchFingerprint(host, port, QrPairing.PROBE_TIMEOUT_MS)
            }
            ui {
                val plan = QrPairing.plan(payload, reach, usb)
                if (plan == null) {
                    done(getString(if (reach.mismatch) R.string.scan_mismatch else R.string.scan_unreachable))
                } else {
                    confirmReplace(payload, plan, done)
                }
            }
        }.start()
    }

    /** A QR never replaces a pairing on its own: one question naming everything it would replace. */
    private fun confirmReplace(payload: QrPayload, plan: QrPairing.Plan, done: (String) -> Unit) {
        val usbName = if (plan.usbPort != null && prefs.usb != null) getString(R.string.mode_usb_short) else null
        val wifiName = prefs.wifi?.takeIf { plan.wifi != null }
            ?.let { getString(R.string.scan_replace_wifi, it.host, it.port) }
        val replaced = listOfNotNull(usbName, wifiName)
        if (replaced.isEmpty()) {
            pairScanned(payload, plan, done)
            return
        }
        val current = if (replaced.size == 2) {
            getString(R.string.scan_replace_both, replaced[0], replaced[1])
        } else {
            replaced[0]
        }
        val found = plan.wifi?.let { "${it.host}:${it.port}" } ?: getString(R.string.mode_usb_short)
        scanMessage("")
        AlertDialog.Builder(this)
            .setTitle(R.string.scan_replace_title)
            .setMessage(getString(R.string.scan_replace_message, current, payload.name, found))
            .setPositiveButton(R.string.scan_replace_confirm) { _, _ -> pairScanned(payload, plan, done) }
            .setNegativeButton(R.string.scan_replace_keep) { _, _ -> done("") }
            .setOnCancelListener { done("") }
            .show()
    }

    /** Pairs once, over a connection pinned to the certificate in the QR, and stores what the plan says. */
    private fun pairScanned(payload: QrPayload, plan: QrPairing.Plan, done: (String) -> Unit) {
        scanMessage(getString(R.string.wifi_pairing))
        val name = deviceName()
        Thread {
            val result = WifiPairing.pair(plan.request.host, plan.request.port, payload.fingerprint, payload.code, name)
            ui {
                when (result) {
                    is PairResult.Success -> {
                        if (prefs.storeScanned(plan, Fingerprint.toHex(payload.fingerprint), result.token)) {
                            paired(
                                when {
                                    plan.usbPort != null && plan.wifi != null -> R.string.both_paired
                                    plan.usbPort != null -> R.string.usb_paired
                                    else -> R.string.wifi_paired
                                },
                            )
                        } else {
                            done(getString(R.string.pair_store_failed))
                        }
                    }
                    PairResult.WrongCode -> done(getString(R.string.scan_expired))
                    is PairResult.Locked -> done(getString(R.string.wifi_locked, result.retryAfterSecs))
                    PairResult.ProofMismatch -> done(getString(R.string.wifi_proof_failed))
                    PairResult.CertificateChanged -> done(getString(R.string.wifi_cert_changed))
                    PairResult.Unreachable -> done(getString(R.string.scan_unreachable))
                }
            }
        }.start()
    }

    private fun paired(message: Int) {
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
        finish()
    }

    private fun deviceName(): String =
        findViewById<EditText>(R.id.device_name).text.toString().trim().ifEmpty { "Tablet" }

    /** Keeps a fresh pairing, switches to its mode and closes; false when the Keystore refused. */
    private fun store(host: String, port: Int, fingerprint: ByteArray, token: String): Boolean {
        val hex = Fingerprint.toHex(fingerprint)
        val stored = if (usb) {
            prefs.usb = PairedUsb(hex, token)
            prefs.usb != null
        } else {
            prefs.wifi = PairedPc(host, port, hex, token)
            prefs.wifi != null
        }
        if (stored) {
            prefs.mode = if (usb) Prefs.MODE_USB else Prefs.MODE_WIFI
            paired(if (usb) R.string.usb_paired else R.string.wifi_paired)
        }
        return stored
    }

    private fun startSearch() {
        search.isEnabled = false
        results.removeAllViews()
        searchStatus.setText(R.string.wifi_searching)
        Thread {
            var count = 0
            try {
                Discovery.search(this, SEARCH_MS) { pc ->
                    count++
                    ui { addResult(pc) }
                }
            } catch (_: java.io.IOException) {
                // No network: reported as "none found" below.
            }
            ui {
                search.isEnabled = true
                searchStatus.setText(if (count == 0) R.string.wifi_none_found else R.string.wifi_search)
                if (count > 0) searchStatus.text = ""
            }
        }.start()
    }

    private fun addResult(pc: FoundPc) {
        val button = Button(this)
        button.isAllCaps = false
        button.text = getString(
            R.string.wifi_found_item, pc.name, pc.host, pc.port, Fingerprint.display(pc.fingerprint, 4),
        )
        button.setOnClickListener { select(pc.host, pc.port, pc.fingerprint) }
        results.addView(button)
    }

    /** Reads the PC's certificate fingerprint (nothing is sent) and shows it for comparison. */
    private fun select(host: String, port: Int, announcedFp: String?) {
        pairSection.visibility = View.GONE
        pairStatus.setText(R.string.wifi_checking)
        pairSection.visibility = View.VISIBLE
        pairButton.isEnabled = false
        Thread {
            val fp = WifiPairing.fetchFingerprint(host, port)
            ui {
                if (fp == null) {
                    pairStatus.setText(if (usb) R.string.usb_unreachable else R.string.wifi_unreachable)
                    // USB: Pair tries again (the cable may just have been plugged in).
                    pairButton.isEnabled = usb
                } else if (announcedFp != null && Fingerprint.toHex(fp) != announcedFp) {
                    pairSection.visibility = View.GONE
                    Toast.makeText(this, R.string.wifi_mismatch_discovery, Toast.LENGTH_LONG).show()
                } else {
                    this.host = host
                    this.port = port
                    this.shown = fp
                    this.announced = announcedFp
                    target.text = getString(R.string.wifi_target, host, port)
                    fingerprintView.text = Fingerprint.display(Fingerprint.toHex(fp))
                    pairStatus.text = ""
                    pairButton.isEnabled = true
                }
            }
        }.start()
    }

    private fun pair() {
        val fp = shown ?: run {
            if (usb) select(USB_HOST, prefs.port, null)
            return
        }
        // The PC proves it knows the code before the code leaves the tablet: the typed tag must fit the
        // certificate fingerprint read above, which is also the only one the pairing request will accept.
        val code = when (val check = PairInput.check(findViewById<EditText>(R.id.code).text.toString(), fp)) {
            PairInputCheck.Malformed -> {
                pairStatus.setText(R.string.wifi_code_invalid)
                return
            }
            PairInputCheck.TagMismatch -> {
                pairStatus.setText(R.string.pair_tag_mismatch)
                Toast.makeText(this, R.string.pair_tag_mismatch, Toast.LENGTH_LONG).show()
                return
            }
            is PairInputCheck.Authenticated -> check.code
        }
        val name = deviceName()
        pairButton.isEnabled = false
        pairStatus.setText(R.string.wifi_pairing)
        val host = host
        val port = port
        Thread {
            val result = WifiPairing.pair(host, port, fp, code, name)
            ui {
                pairButton.isEnabled = true
                when (result) {
                    is PairResult.Success -> {
                        // The Keystore may refuse: never fall back to keeping the token in the clear.
                        if (!store(host, port, fp, result.token)) pairStatus.setText(R.string.pair_store_failed)
                    }
                    PairResult.WrongCode -> pairStatus.setText(R.string.wifi_wrong_code)
                    is PairResult.Locked -> pairStatus.text = getString(R.string.wifi_locked, result.retryAfterSecs)
                    PairResult.ProofMismatch -> {
                        pairSection.visibility = View.GONE
                        pairStatus.setText(R.string.wifi_proof_failed)
                        Toast.makeText(this, R.string.wifi_proof_failed, Toast.LENGTH_LONG).show()
                    }
                    PairResult.CertificateChanged -> {
                        pairSection.visibility = View.GONE
                        Toast.makeText(this, R.string.wifi_cert_changed, Toast.LENGTH_LONG).show()
                    }
                    PairResult.Unreachable -> pairStatus.setText(if (usb) R.string.usb_unreachable else R.string.wifi_unreachable)
                }
            }
        }.start()
    }

    companion object {
        /** Boolean extra: pair over USB (loopback) instead of Wi-Fi. */
        const val EXTRA_USB = "usb"
        private const val USB_HOST = "127.0.0.1"
        private const val SEARCH_MS = 3_000
        private const val REQUEST_CAMERA = 1
        private const val REQUEST_SCAN = 2
    }
}
