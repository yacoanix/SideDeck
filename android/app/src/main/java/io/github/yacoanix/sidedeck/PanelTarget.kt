package io.github.yacoanix.sidedeck

/**
 * The one PC the WebView may load and talk to: its address, the certificate fingerprint pinned at pairing and
 * the device token for it. Pure Kotlin (no Android classes), unit tested.
 *
 * In USB mode the address is always loopback (the PC side runs `adb reverse`); the pin, not the address, is what
 * identifies the PC, because any other app on the tablet could listen on the same loopback port.
 */
class PanelTarget private constructor(
    val usb: Boolean,
    val host: String,
    val port: Int,
    val fingerprint: String,
    val token: String,
) {
    /** The URL to load. */
    val url: String
        get() = if (usb) PanelOrigin.url(port) else PanelOrigin.wifiUrl(host, port)

    /** True when a page (or a request, or a certificate error) at this address belongs to the pinned PC. */
    fun allows(scheme: String?, host: String?, urlPort: Int): Boolean =
        if (usb) {
            PanelOrigin.isAllowed(scheme, host, urlPort, port)
        } else {
            PanelOrigin.isAllowedWifi(scheme, host, urlPort, this.host, port)
        }

    /** True when [der] is exactly the pinned certificate. */
    fun pins(der: ByteArray?): Boolean = Fingerprint.matchesPin(der, fingerprint)

    // Never print the token (logs, crash reports).
    override fun toString() = "PanelTarget(usb=$usb, host=$host, port=$port)"

    companion object {
        fun usb(port: Int, fingerprint: String, token: String) =
            PanelTarget(true, PanelOrigin.USB_HOST, port, fingerprint, token)

        fun wifi(host: String, port: Int, fingerprint: String, token: String) =
            PanelTarget(false, host, port, fingerprint, token)
    }
}
