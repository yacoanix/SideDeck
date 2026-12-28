package io.github.yacoanix.sidedeck

import android.Manifest
import android.app.Activity
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.InputType
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.RadioGroup
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast

/** In-app settings: panel port, USB or Wi-Fi mode and their pairings, screen type (burn-in warning), launcher mode. */
class SettingsActivity : Activity() {
    private lateinit var prefs: Prefs

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        setContentView(R.layout.activity_settings)

        val port = findViewById<EditText>(R.id.port)
        port.inputType = InputType.TYPE_CLASS_NUMBER
        findViewById<Button>(R.id.port_save).setOnClickListener {
            val value = port.text.toString().toIntOrNull()
            if (value != null && PanelOrigin.isValidPort(value)) {
                prefs.port = value
                Toast.makeText(this, R.string.port_saved, Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(this, R.string.port_invalid, Toast.LENGTH_LONG).show()
            }
        }

        setUpConnection()
        val wake = findViewById<Switch>(R.id.wake_switch)
        wake.isChecked = prefs.wakeOnUnlock
        wake.setOnCheckedChangeListener { _, checked ->
            prefs.wakeOnUnlock = checked
            if (checked) askForNotifications()
            showNotificationsWarning()
        }
        findViewById<View>(R.id.wake_blocked).setOnClickListener {
            startActivity(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
            )
        }

        val power = findViewById<Switch>(R.id.power_switch)
        power.isChecked = prefs.powerSaving
        power.setOnCheckedChangeListener { _, checked -> prefs.powerSaving = checked }

        val warning = findViewById<TextView>(R.id.oled_warning)
        val group = findViewById<RadioGroup>(R.id.oled_group)
        group.check(
            when (prefs.oled) {
                Prefs.OLED_YES -> R.id.oled_yes
                Prefs.OLED_NO -> R.id.oled_no
                Prefs.OLED_UNSURE -> R.id.oled_unsure
                else -> View.NO_ID
            },
        )
        warning.visibility = if (prefs.oled == Prefs.OLED_YES) View.VISIBLE else View.GONE
        group.setOnCheckedChangeListener { _, id ->
            prefs.oled = when (id) {
                R.id.oled_yes -> Prefs.OLED_YES
                R.id.oled_no -> Prefs.OLED_NO
                else -> Prefs.OLED_UNSURE
            }
            warning.visibility = if (id == R.id.oled_yes) View.VISIBLE else View.GONE
        }

        val home = findViewById<Switch>(R.id.home_switch)
        home.isChecked = packageManager.getComponentEnabledSetting(homeAlias()) ==
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED
        home.setOnCheckedChangeListener { _, checked ->
            packageManager.setComponentEnabledSetting(
                homeAlias(),
                if (checked) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
        }
        findViewById<Button>(R.id.home_choose).setOnClickListener {
            try {
                startActivity(Intent(Settings.ACTION_HOME_SETTINGS))
            } catch (_: RuntimeException) {
                // No settings screen for it on this device: the Home button prompt still works.
            }
        }

        val versionName = packageManager.getPackageInfo(packageName, 0).versionName
        findViewById<TextView>(R.id.version).text = getString(R.string.version_format, versionName)
        findViewById<Button>(R.id.close).setOnClickListener { finish() }
    }

    /** Connection mode (USB or Wi-Fi), the USB-to-Wi-Fi fallback and the Wi-Fi pairing. */
    private fun setUpConnection() {
        val group = findViewById<RadioGroup>(R.id.mode_group)
        group.check(if (prefs.mode == Prefs.MODE_WIFI) R.id.mode_wifi else R.id.mode_usb)
        group.setOnCheckedChangeListener { _, id ->
            prefs.mode = if (id == R.id.mode_wifi) Prefs.MODE_WIFI else Prefs.MODE_USB
        }
        val fallback = findViewById<Switch>(R.id.fallback_switch)
        fallback.isChecked = prefs.autoFallback
        fallback.setOnCheckedChangeListener { _, checked -> prefs.autoFallback = checked }
        findViewById<Button>(R.id.usb_setup).setOnClickListener {
            startActivity(Intent(this, WifiSetupActivity::class.java).putExtra(WifiSetupActivity.EXTRA_USB, true))
        }
        findViewById<Button>(R.id.usb_forget).setOnClickListener {
            prefs.usb = null
            Toast.makeText(this, R.string.usb_forgotten, Toast.LENGTH_SHORT).show()
            showWifiStatus()
        }
        findViewById<Button>(R.id.wifi_setup).setOnClickListener {
            startActivity(Intent(this, WifiSetupActivity::class.java))
        }
        findViewById<Button>(R.id.wifi_forget).setOnClickListener {
            prefs.wifi = null
            Toast.makeText(this, R.string.wifi_forgotten, Toast.LENGTH_SHORT).show()
            showWifiStatus()
        }
    }

    /** For the quiet notice of the waiting service; it works without it. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT < 33) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        prefs.notificationsAsked = true
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
    }

    private fun showNotificationsWarning() {
        val blocked = prefs.wakeOnUnlock && !getSystemService(NotificationManager::class.java).areNotificationsEnabled()
        findViewById<View>(R.id.wake_blocked).visibility = if (blocked) View.VISIBLE else View.GONE
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        showNotificationsWarning()
    }

    private fun showWifiStatus() {
        val usb = prefs.usb
        findViewById<TextView>(R.id.usb_status).text = if (usb == null) {
            getString(R.string.usb_status_none)
        } else {
            getString(R.string.usb_status_paired, Fingerprint.display(usb.fingerprint, 4) + "…")
        }
        findViewById<Button>(R.id.usb_forget).isEnabled = usb != null
        val paired = prefs.wifi
        findViewById<TextView>(R.id.wifi_status).text = if (paired == null) {
            getString(R.string.wifi_status_none)
        } else {
            getString(R.string.wifi_status_paired, paired.host, paired.port, Fingerprint.display(paired.fingerprint, 4) + "…")
        }
        findViewById<Button>(R.id.wifi_forget).isEnabled = paired != null
    }

    override fun onResume() {
        super.onResume()
        // A scanned pairing may have changed the port.
        findViewById<EditText>(R.id.port).setText(prefs.port.toString())
        showWifiStatus()
        showNotificationsWarning()
        // A pairing just completed in the setup screen may have switched the mode.
        findViewById<RadioGroup>(R.id.mode_group)
            .check(if (prefs.mode == Prefs.MODE_WIFI) R.id.mode_wifi else R.id.mode_usb)
    }

    private fun homeAlias() = ComponentName(this, "$packageName.HomeAlias")
}
