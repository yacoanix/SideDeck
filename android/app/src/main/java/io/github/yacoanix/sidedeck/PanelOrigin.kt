package io.github.yacoanix.sidedeck

/** Pure helpers describing the one origin the WebView may talk to (no Android classes, unit tested). */
object PanelOrigin {
    const val DEFAULT_PORT = 47130
    const val MIN_PORT = 1024
    const val MAX_PORT = 65535

    private val hosts = setOf("localhost", "127.0.0.1")

    fun isValidPort(port: Int): Boolean = port in MIN_PORT..MAX_PORT

    /** The URL the panel is loaded from. Always loopback: the PC side runs `adb reverse`. */
    fun url(port: Int): String = "http://localhost:$port/"

    /** True only for http(s) loopback on [port]; anything else is blocked. */
    fun isAllowed(scheme: String?, host: String?, urlPort: Int, port: Int): Boolean =
        scheme == "http" && host != null && host.lowercase() in hosts && urlPort == port
}
