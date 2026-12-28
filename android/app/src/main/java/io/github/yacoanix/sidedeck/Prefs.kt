package io.github.yacoanix.sidedeck

import android.content.Context

/** A PC paired over Wi-Fi: where it is, the certificate it must present and the token for it. */
data class PairedPc(val host: String, val port: Int, val fingerprint: String, val token: String) {
    // Never print the token (logs, crash reports).
    override fun toString() = "PairedPc(host=$host, port=$port)"
}

/** A PC paired over USB: the certificate it must present on the loopback port and the token for it. */
data class PairedUsb(val fingerprint: String, val token: String) {
    // Never print the token (logs, crash reports).
    override fun toString() = "PairedUsb()"
}

/**
 * Local settings. Both pairings (USB and Wi-Fi) live here, in app-private preferences, and their tokens are
 * sealed with a Keystore key (see [TokenVault]); no token is ever kept by the WebView. The page only gets its
 * token through the `SideDeck.getToken()` bridge, and only on the pinned origin. The file is also excluded from
 * backups and device transfer (see the data extraction rules).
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
            val token = readToken(SLOT_WIFI, KEY_WIFI_TOKEN) ?: return null
            return PairedPc(host, port, fp.lowercase(), token)
        }
        set(value) {
            val editor = prefs.edit()
            // Nothing is stored when the token cannot be sealed: the caller reads the value back to check.
            val sealed = value?.let { TokenVault.seal(SLOT_WIFI, it.token) }
            if (value == null || sealed == null) {
                editor.remove(KEY_WIFI_HOST).remove(KEY_WIFI_PORT).remove(KEY_WIFI_FP).remove(KEY_WIFI_TOKEN)
            } else {
                editor.putString(KEY_WIFI_HOST, value.host).putInt(KEY_WIFI_PORT, value.port)
                    .putString(KEY_WIFI_FP, value.fingerprint).putString(KEY_WIFI_TOKEN, sealed)
            }
            editor.apply()
        }

    /** The USB pairing, or null when the device was never paired over USB (or the stored data is unusable). */
    var usb: PairedUsb?
        get() {
            val fp = prefs.getString(KEY_USB_FP, null)?.takeIf { Fingerprint.fromHex(it) != null } ?: return null
            val token = readToken(SLOT_USB, KEY_USB_TOKEN) ?: return null
            return PairedUsb(fp.lowercase(), token)
        }
        set(value) {
            val editor = prefs.edit()
            val sealed = value?.let { TokenVault.seal(SLOT_USB, it.token) }
            if (value == null || sealed == null) {
                editor.remove(KEY_USB_FP).remove(KEY_USB_TOKEN)
            } else {
                editor.putString(KEY_USB_FP, value.fingerprint).putString(KEY_USB_TOKEN, sealed)
            }
            editor.apply()
        }

    /**
     * Stores both channels of a scanned pairing, the port and the mode in one write. False, with nothing changed,
     * when the Keystore refuses to seal any of the tokens.
     */
    fun storeScanned(plan: QrPairing.Plan, fingerprint: String, token: String): Boolean {
        val entries = scannedEntries(plan, fingerprint, token, TokenVault::seal) ?: return false
        val editor = prefs.edit()
        for ((key, value) in entries) {
            if (value is Int) editor.putInt(key, value) else editor.putString(key, value.toString())
        }
        editor.apply()
        return true
    }

    /** Fixed brightness in percent last asked for by the PC; null means the device's own. */
    var panelBrightness: Int?
        get() = ScreenBrightness.percent(prefs.getInt(KEY_BRIGHTNESS, -1))
        set(value) {
            val editor = prefs.edit()
            if (value == null) editor.remove(KEY_BRIGHTNESS) else editor.putInt(KEY_BRIGHTNESS, value)
            editor.apply()
        }

    /** Wi-Fi: wake the screen when the PC is unlocked, if SideDeck was showing when it went off. */
    var wakeOnUnlock: Boolean
        get() = prefs.getBoolean(KEY_WAKE, true)
        set(value) = prefs.edit().putBoolean(KEY_WAKE, value).apply()

    /** Draw less often while the battery goes down, see [PowerSaver]. */
    var powerSaving: Boolean
        get() = prefs.getBoolean(KEY_POWER_SAVING, true)
        set(value) = prefs.edit().putBoolean(KEY_POWER_SAVING, value).apply()

    /** The notification permission is asked for once; later it is the system settings' business. */
    var notificationsAsked: Boolean
        get() = prefs.getBoolean(KEY_NOTIFICATIONS_ASKED, false)
        set(value) = prefs.edit().putBoolean(KEY_NOTIFICATIONS_ASKED, value).apply()

    /** True once the WebView storage of older versions (which kept the USB token) has been wiped. */
    var legacyWebDataCleared: Boolean
        get() = prefs.getBoolean(KEY_LEGACY_CLEARED, false)
        set(value) = prefs.edit().putBoolean(KEY_LEGACY_CLEARED, value).apply()

    /**
     * The token stored under [key]. A value written in the clear by an older version is sealed in place (or deleted
     * if sealing fails); it was only ever in this app-private file. A value that cannot be opened counts as no pairing.
     */
    private fun readToken(slot: String, key: String): String? {
        val stored = prefs.getString(key, null)?.takeIf { it.isNotEmpty() } ?: return null
        if (TokenCodec.isSealed(stored)) return TokenVault.open(slot, stored)
        val sealed = TokenVault.seal(slot, stored)
        if (sealed == null) {
            // Sealing is unavailable: never leave the legacy cleartext token behind; the device counts as unpaired.
            prefs.edit().remove(key).apply()
            return null
        }
        prefs.edit().putString(key, sealed).apply()
        return stored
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
        private const val KEY_USB_FP = "usb_fp"
        private const val KEY_USB_TOKEN = "usb_token"
        private const val KEY_LEGACY_CLEARED = "legacy_web_data_cleared"
        private const val KEY_BRIGHTNESS = "panel_brightness"
        private const val KEY_WAKE = "wake_on_unlock"
        private const val KEY_POWER_SAVING = "power_saving"
        private const val KEY_NOTIFICATIONS_ASKED = "notifications_asked"
        private const val SLOT_WIFI = "wifi"
        private const val SLOT_USB = "usb"

        /** The values [storeScanned] writes, or null when a token cannot be sealed. Pure, unit tested. */
        internal fun scannedEntries(
            plan: QrPairing.Plan,
            fingerprint: String,
            token: String,
            seal: (slot: String, token: String) -> String?,
        ): Map<String, Any>? {
            val entries = mutableMapOf<String, Any>(KEY_MODE to plan.mode)
            plan.usbPort?.let {
                entries[KEY_USB_TOKEN] = seal(SLOT_USB, token) ?: return null
                entries[KEY_USB_FP] = fingerprint
                entries[KEY_PORT] = it
            }
            plan.wifi?.let {
                entries[KEY_WIFI_TOKEN] = seal(SLOT_WIFI, token) ?: return null
                entries[KEY_WIFI_FP] = fingerprint
                entries[KEY_WIFI_HOST] = it.host
                entries[KEY_WIFI_PORT] = it.port
            }
            return entries
        }
    }
}
