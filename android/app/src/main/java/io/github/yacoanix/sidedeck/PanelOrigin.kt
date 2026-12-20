package io.github.yacoanix.sidedeck

/** Pure helpers describing the one origin the WebView may talk to (no Android classes, unit tested). */
object PanelOrigin {
    const val DEFAULT_PORT = 47130
    const val DEFAULT_LAN_PORT = 47132
    const val MIN_PORT = 1024
    const val MAX_PORT = 65535

    /** The one USB host: an IPv4 literal, so another app on [::1] can never answer instead of the PC. */
    const val USB_HOST = "127.0.0.1"

    /** Whether a finished page load should reveal the WebView: only a real page of a paired target that did not fail. */
    fun shouldShowPanel(hasTarget: Boolean, failed: Boolean, url: String?): Boolean =
        hasTarget && !failed && url != null && url != "about:blank"

    fun isValidPort(port: Int): Boolean = port in MIN_PORT..MAX_PORT

    /** The URL the panel is loaded from in USB mode: TLS on loopback, the PC side runs `adb reverse`. */
    fun url(port: Int): String = "https://127.0.0.1:$port/"

    /** True only for the USB loopback host. */
    fun isLoopback(host: String?): Boolean = host != null && host == USB_HOST

    /** True only for https on loopback and [port]; anything else (plain http included) is blocked. */
    fun isAllowed(scheme: String?, host: String?, urlPort: Int, port: Int): Boolean =
        scheme == "https" && isLoopback(host) && urlPort == port

    /** The URL of the panel in Wi-Fi mode: TLS to the paired PC. */
    fun wifiUrl(host: String, port: Int): String = "https://$host:$port/"

    /** True only for https on exactly the paired host and port. */
    fun isAllowedWifi(scheme: String?, host: String?, urlPort: Int, pinnedHost: String, pinnedPort: Int): Boolean =
        scheme == "https" && host != null && host.equals(pinnedHost, ignoreCase = true) && urlPort == pinnedPort

    /** The IPv4 address in [text] when it is a dotted quad in a private (RFC 1918) range, else null. */
    fun privateIpv4(text: String): String? {
        val parts = text.trim().split('.')
        if (parts.size != 4) return null
        val n = parts.map { p ->
            if (p.isEmpty() || p.length > 3 || !p.all { it in '0'..'9' }) return null
            p.toInt().takeIf { it in 0..255 } ?: return null
        }
        val private = n[0] == 10 || (n[0] == 172 && n[1] in 16..31) || (n[0] == 192 && n[1] == 168)
        return if (private) n.joinToString(".") else null
    }

    /** `host` and `port` from `ip` or `ip:port` (the default Wi-Fi port when omitted), or null if invalid. */
    fun parseHostPort(text: String): Pair<String, Int>? {
        val trimmed = text.trim()
        val colon = trimmed.indexOf(':')
        val hostPart = if (colon < 0) trimmed else trimmed.substring(0, colon)
        val port = if (colon < 0) DEFAULT_LAN_PORT else trimmed.substring(colon + 1).toIntOrNull() ?: return null
        val host = privateIpv4(hostPart) ?: return null
        return if (isValidPort(port)) host to port else null
    }
}
