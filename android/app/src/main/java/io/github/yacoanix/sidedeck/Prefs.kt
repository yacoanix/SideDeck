package io.github.yacoanix.sidedeck

import android.content.Context

/** Local, non-sensitive settings. The pairing token is kept by the panel in the WebView storage. */
class Prefs(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var port: Int
        get() = prefs.getInt(KEY_PORT, PanelOrigin.DEFAULT_PORT).takeIf(PanelOrigin::isValidPort)
            ?: PanelOrigin.DEFAULT_PORT
        set(value) {
            if (PanelOrigin.isValidPort(value)) prefs.edit().putInt(KEY_PORT, value).apply()
        }

    /** One of [OLED_YES], [OLED_NO], [OLED_UNSURE]; null until the first-run question is answered. */
    var oled: String?
        get() = prefs.getString(KEY_OLED, null)
        set(value) = prefs.edit().putString(KEY_OLED, value).apply()

    companion object {
        const val OLED_YES = "yes"
        const val OLED_NO = "no"
        const val OLED_UNSURE = "unsure"
        private const val KEY_PORT = "port"
        private const val KEY_OLED = "oled"
    }
}
