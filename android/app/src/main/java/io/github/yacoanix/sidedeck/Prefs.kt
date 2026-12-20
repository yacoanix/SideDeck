package io.github.yacoanix.sidedeck

import android.content.Context

/** A PC paired over Wi-Fi: where it is, the certificate it must present and the token for it. */
data class PairedPc(val host: String, val port: Int, val fingerprint: String, val token: String) {
    // Never print the token (logs, crash reports).
    override fun toString() = "PairedPc(host=$host, port=$port)"
}

/**
 * Local settings. In USB mode the pairing token is kept by the panel in the WebView storage. The Wi-Fi pairing
 * (including its token) lives in app-private preferences: EncryptedSharedPreferences needs AndroidX, which the
 * app avoids on purpose, and the file is only readable by this app (no backup, no device transfer, see the
 * data extraction rules).
 */
class Prefs(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var port: Int
        get() = prefs.getInt(KEY_PORT, PanelOrigin.DEFAULT_PORT).takeIf(PanelOrigin::isValidPort)
            ?: PanelOrigin.DEFAULT_PORT
        set(value) {
            if (PanelOrigin.isValidPort(value)) prefs.edit().putInt(KEY_PORT, value).apply()
        }

    /** [MODE_USB] (default) or [MODE_WIFI]. */
    var mode: String
        get() = if (prefs.getString(KEY_MODE, MODE_USB) == MODE_WIFI) MODE_WIFI else MODE_USB
        set(value) = prefs.edit().putString(KEY_MODE, if (value == MODE_WIFI) MODE_WIFI else MODE_USB).apply()

    /** In USB mode, try the Wi-Fi pairing when the loopback panel cannot be reached. */
    var autoFallback: Boolean
        get() = prefs.getBoolean(KEY_FALLBACK, true)
        set(value) = prefs.edit().putBoolean(KEY_FALLBACK, value).apply()

    /** The Wi-Fi pairing, or null when the device was never paired (or the stored data is incomplete). */
    var wifi: PairedPc?
        get() {
            val host = prefs.getString(KEY_WIFI_HOST, null)?.let(PanelOrigin::privateIpv4) ?: return null
            val port = prefs.getInt(KEY_WIFI_PORT, 0).takeIf(PanelOrigin::isValidPort) ?: return null
            val fp = prefs.getString(KEY_WIFI_FP, null)?.takeIf { Fingerprint.fromHex(it) != null } ?: return null
            val token = prefs.getString(KEY_WIFI_TOKEN, null)?.takeIf { it.isNotEmpty() } ?: return null
            return PairedPc(host, port, fp.lowercase(), token)
        }
        set(value) {
            val editor = prefs.edit()
            if (value == null) {
                editor.remove(KEY_WIFI_HOST).remove(KEY_WIFI_PORT).remove(KEY_WIFI_FP).remove(KEY_WIFI_TOKEN)
            } else {
                editor.putString(KEY_WIFI_HOST, value.host).putInt(KEY_WIFI_PORT, value.port)
                    .putString(KEY_WIFI_FP, value.fingerprint).putString(KEY_WIFI_TOKEN, value.token)
            }
            editor.apply()
        }

    /** One of [OLED_YES], [OLED_NO], [OLED_UNSURE]; null until the first-run question is answered. */
    var oled: String?
        get() = prefs.getString(KEY_OLED, null)
        set(value) = prefs.edit().putString(KEY_OLED, value).apply()

    companion object {
        const val MODE_USB = "usb"
        const val MODE_WIFI = "wifi"
        const val OLED_YES = "yes"
        const val OLED_NO = "no"
        const val OLED_UNSURE = "unsure"
        private const val KEY_PORT = "port"
        private const val KEY_MODE = "mode"
        private const val KEY_FALLBACK = "auto_fallback"
        private const val KEY_WIFI_HOST = "wifi_host"
        private const val KEY_WIFI_PORT = "wifi_port"
        private const val KEY_WIFI_FP = "wifi_fp"
        private const val KEY_WIFI_TOKEN = "wifi_token"
        private const val KEY_OLED = "oled"
    }
}
