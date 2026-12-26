package io.github.yacoanix.sidedeck

/**
 * Pairing from a scanned QR: finds which channels (USB loopback, the offered LAN addresses) present the certificate
 * named in the code, then pairs once over one of them; the token is valid on both. No weaker path: the pin is set
 * before the first connection, nothing is sent to a server with any other certificate, the answer's `certProof` is
 * still verified and a channel whose certificate was not seen to match is never stored. Pure Kotlin, unit tested.
 */
object QrPairing {
    /** Time each address gets to connect and finish the handshake (loopback and at most four others). */
    const val PROBE_TIMEOUT_MS = 2_000

    data class Endpoint(val host: String, val port: Int)

    /** What answered with the certificate in the QR; [mismatch] when something answered with another one. */
    data class Reach(val usb: Boolean, val wifiHost: String?, val mismatch: Boolean)

    /**
     * Probes loopback and then the LAN addresses in order, up to the first that matches. [fetch] returns the
     * fingerprint a server presents, or null when unreachable; it sends no data.
     */
    fun probe(payload: QrPayload, fetch: (host: String, port: Int) -> ByteArray?): Reach {
        var mismatch = false
        fun matches(host: String, port: Int): Boolean {
            val seen = fetch(host, port) ?: return false
            return Fingerprint.same(seen, payload.fingerprint).also { if (!it) mismatch = true }
        }
        val usb = matches(PanelOrigin.USB_HOST, payload.usbPort)
        val wifiHost = payload.addresses.firstOrNull { matches(it, payload.lanPort) }
        return Reach(usb, wifiHost, mismatch)
    }

    /**
     * What a successful pairing stores: [usbPort] for USB, [wifi] for Wi-Fi (null: that channel is left as it is),
     * the connection [mode] and the one [request] endpoint the code is sent to.
     */
    data class Plan(val usbPort: Int?, val wifi: Endpoint?, val mode: String, val request: Endpoint)

    /**
     * The mode is the one of the screen the user started from when that channel matched, else the other one, and
     * the request goes over that same channel. Null when nothing matched: nothing may be sent.
     */
    fun plan(payload: QrPayload, reach: Reach, startedUsb: Boolean): Plan? {
        val usb = if (reach.usb) Endpoint(PanelOrigin.USB_HOST, payload.usbPort) else null
        val wifi = reach.wifiHost?.let { Endpoint(it, payload.lanPort) }
        val request = (if (startedUsb) usb ?: wifi else wifi ?: usb) ?: return null
        val mode = if (request == usb) Prefs.MODE_USB else Prefs.MODE_WIFI
        return Plan(usb?.port, wifi, mode, request)
    }
}
