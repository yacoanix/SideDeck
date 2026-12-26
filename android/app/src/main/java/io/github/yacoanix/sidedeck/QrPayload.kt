package io.github.yacoanix.sidedeck

/**
 * What the PC's pairing QR says:
 * `SDPAIR|2|<code>|<usb port>|<wifi port>|<fingerprint>|<ip>[,<ip>...]|<pc name>` (built in
 * src-tauri/src/security/qr.rs, shared test vectors). Anything scanned is untrusted input: the length is bounded and
 * every field is checked strictly before the tablet connects anywhere. The loopback host is never read from it
 * ([PanelOrigin.USB_HOST]). Pure Kotlin, unit tested.
 */
data class QrPayload(
    val code: String,
    /** The panel port on the loopback interface (USB, through `adb reverse`). */
    val usbPort: Int,
    /** The port of the Wi-Fi listeners at [addresses]. */
    val lanPort: Int,
    /** The SHA-256 of the PC's certificate: pinned before the first connection. */
    val fingerprint: ByteArray,
    /** Private LAN addresses of the PC; empty while its Wi-Fi mode serves nothing. */
    val addresses: List<String>,
    val name: String,
) {
    // Never print the code (logs, crash reports).
    override fun toString() = "QrPayload(addresses=$addresses, usbPort=$usbPort, lanPort=$lanPort)"

    companion object {
        /** Start of every SideDeck payload, whatever its version. */
        const val PREFIX = "SDPAIR|"
        private const val VERSION = 2
        private const val MAX_LENGTH = 512
        private const val MAX_ADDRESSES = 4
        private const val MAX_NAME = 32

        fun parse(text: String): QrResult {
            if (!text.startsWith(PREFIX)) return QrResult.NotSideDeck
            if (text.length > MAX_LENGTH) return QrResult.Malformed
            val fields = text.split('|')
            val version = fields.getOrElse(1) { "" }
            val number = version.takeIf(::isNumber)?.toInt() ?: return QrResult.Malformed
            if (number > VERSION) return QrResult.NewerVersion
            if (number != VERSION || fields.size != 8) return QrResult.Malformed
            val code = fields[2]
            if (code.length != PairTag.CODE_LENGTH || !code.all { it in '0'..'9' }) return QrResult.Malformed
            val usbPort = port(fields[3]) ?: return QrResult.Malformed
            val lanPort = port(fields[4]) ?: return QrResult.Malformed
            val fingerprint = Fingerprint.fromHex(fields[5]) ?: return QrResult.Malformed
            val addresses = if (fields[6].isEmpty()) emptyList() else fields[6].split(',')
            // Canonical private IPv4 literals only: never a host name, never a public address.
            if (addresses.size > MAX_ADDRESSES || addresses.any { PanelOrigin.privateIpv4(it) != it }) {
                return QrResult.Malformed
            }
            val name = fields[7].filter { !it.isISOControl() }.trim().take(MAX_NAME)
            return QrResult.Valid(QrPayload(code, usbPort, lanPort, fingerprint, addresses.distinct(), name))
        }

        private fun port(s: String) = s.takeIf(::isNumber)?.toInt()?.takeIf(PanelOrigin::isValidPort)

        private fun isNumber(s: String) = s.length in 1..5 && s[0] != '0' && s.all { it in '0'..'9' }
    }
}

/** Outcome of reading a scanned text. */
sealed class QrResult {
    class Valid(val payload: QrPayload) : QrResult()
    object NotSideDeck : QrResult()
    object NewerVersion : QrResult()
    object Malformed : QrResult()
}
