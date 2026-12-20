package io.github.yacoanix.sidedeck

import android.app.Activity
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
        val name = findViewById<EditText>(R.id.device_name).text.toString().trim().ifEmpty { "Tablet" }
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
                        val hex = Fingerprint.toHex(fp)
                        val stored = if (usb) {
                            prefs.usb = PairedUsb(hex, result.token)
                            prefs.usb != null
                        } else {
                            prefs.wifi = PairedPc(host, port, hex, result.token)
                            prefs.wifi != null
                        }
                        if (stored) {
                            prefs.mode = if (usb) Prefs.MODE_USB else Prefs.MODE_WIFI
                            Toast.makeText(this, if (usb) R.string.usb_paired else R.string.wifi_paired, Toast.LENGTH_LONG).show()
                            finish()
                        } else {
                            // The Keystore refused: never fall back to keeping the token in the clear.
                            pairStatus.setText(R.string.pair_store_failed)
                        }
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
    }
}
