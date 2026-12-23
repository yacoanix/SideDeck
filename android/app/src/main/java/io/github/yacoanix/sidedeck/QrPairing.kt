package io.github.yacoanix.sidedeck

/**
 * Pairing from a scanned QR: finds which of the offered addresses presents the certificate named in the code and
 * then runs the ordinary pinned pairing. No weaker path: the pin is set before the first connection, nothing is
 * sent to a server with any other certificate, and the answer's `certProof` is still verified.
 */
object QrPairing {
    /** Time each address gets to connect and finish the handshake (at most four are offered). */
    const val PROBE_TIMEOUT_MS = 2_000

    sealed class Target {
        data class Found(val host: String) : Target()

        /** Something answered, but never with the certificate in the QR. */
        object Mismatch : Target()
        object Unreachable : Target()
    }

    /** Tries [addresses] in order; [fetch] returns the fingerprint a server presents, or null when unreachable. */
    fun locate(addresses: List<String>, fingerprint: ByteArray, fetch: (String) -> ByteArray?): Target {
        var mismatch = false
        for (host in addresses) {
            val seen = fetch(host) ?: continue
            if (Fingerprint.same(seen, fingerprint)) return Target.Found(host)
            mismatch = true
        }
        return if (mismatch) Target.Mismatch else Target.Unreachable
    }
}
