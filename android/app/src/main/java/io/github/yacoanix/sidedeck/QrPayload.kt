package io.github.yacoanix.sidedeck

/**
 * What the PC's pairing QR says: `SDPAIR|1|<code>|<port>|<fingerprint>|<ip>[,<ip>...]|<pc name>` (built in
 * src-tauri/src/security/qr.rs, shared test vectors). Anything scanned is untrusted input: the length is bounded and
 * every field is checked strictly before the tablet connects anywhere. Pure Kotlin, unit tested.
 */
data class QrPayload(
    val code: String,
    val port: Int,
    /** The SHA-256 of the PC's certificate: pinned before the first connection. */
    val fingerprint: ByteArray,
    val addresses: List<String>,
    val name: String,
) {
    // Never print the code (logs, crash reports).
    override fun toString() = "QrPayload(addresses=$addresses, port=$port)"

    companion object {
        /** Start of every SideDeck payload, whatever its version. */
        const val PREFIX = "SDPAIR|"
        private const val VERSION = "1"
        private const val MAX_LENGTH = 512
        private const val MAX_ADDRESSES = 4
        private const val MAX_NAME = 32

        fun parse(text: String): QrResult {
            if (!text.startsWith(PREFIX)) return QrResult.NotSideDeck
            if (text.length > MAX_LENGTH) return QrResult.Malformed
            val fields = text.split('|')
            val version = fields.getOrElse(1) { "" }
            if (version != VERSION) {
                return if (isNumber(version)) QrResult.NewerVersion else QrResult.Malformed
            }
            if (fields.size != 7) return QrResult.Malformed
            val code = fields[2]
            if (code.length != PairTag.CODE_LENGTH || !code.all { it in '0'..'9' }) return QrResult.Malformed
            val port = fields[3].takeIf(::isNumber)?.toIntOrNull()?.takeIf(PanelOrigin::isValidPort)
                ?: return QrResult.Malformed
            val fingerprint = Fingerprint.fromHex(fields[4]) ?: return QrResult.Malformed
            val addresses = fields[5].split(',')
            // Canonical private IPv4 literals only: never a host name, never a public address.
            if (addresses.size > MAX_ADDRESSES || addresses.any { PanelOrigin.privateIpv4(it) != it }) {
                return QrResult.Malformed
            }
            val name = fields[6].filter { !it.isISOControl() }.trim().take(MAX_NAME)
            return QrResult.Valid(QrPayload(code, port, fingerprint, addresses.distinct(), name))
        }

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
