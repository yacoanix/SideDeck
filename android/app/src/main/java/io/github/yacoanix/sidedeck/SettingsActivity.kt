package io.github.yacoanix.sidedeck

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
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

/** In-app settings: panel port, screen type (burn-in warning), launcher mode. */
class SettingsActivity : Activity() {
    private lateinit var prefs: Prefs

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        setContentView(R.layout.activity_settings)

        val port = findViewById<EditText>(R.id.port)
        port.inputType = InputType.TYPE_CLASS_NUMBER
        port.setText(prefs.port.toString())
        findViewById<Button>(R.id.port_save).setOnClickListener {
            val value = port.text.toString().toIntOrNull()
            if (value != null && PanelOrigin.isValidPort(value)) {
                prefs.port = value
                Toast.makeText(this, R.string.port_saved, Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(this, R.string.port_invalid, Toast.LENGTH_LONG).show()
            }
        }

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

    private fun homeAlias() = ComponentName(this, "$packageName.HomeAlias")
}
