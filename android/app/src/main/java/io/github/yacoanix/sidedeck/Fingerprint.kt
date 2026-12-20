package io.github.yacoanix.sidedeck

import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/** Certificate fingerprints (SHA-256 of the DER certificate) and the pairing proof. Pure JVM code, unit tested. */
object Fingerprint {
    const val HEX_LENGTH = 64

    fun sha256(der: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(der)

    fun toHex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    /** The 32 bytes behind a 64-character hex string (any case), or null if it is not one. */
    fun fromHex(hex: String?): ByteArray? {
        if (hex == null || hex.length != HEX_LENGTH) return null
        val out = ByteArray(HEX_LENGTH / 2)
        for (i in out.indices) {
            val hi = Character.digit(hex[i * 2], 16)
            val lo = Character.digit(hex[i * 2 + 1], 16)
            if (hi < 0 || lo < 0) return null
            out[i] = ((hi shl 4) or lo).toByte()
        }
        return out
    }

    /** Uppercase hex in groups of four separated by spaces, limited to [groups] groups (as the editor shows it). */
    fun display(hex: String, groups: Int = 16): String =
        hex.uppercase().chunked(4).take(groups).joinToString(" ")

    /**
     * True when [der] (the certificate the server presented) hashes to the pinned fingerprint. A missing
     * certificate or a malformed pin never matches.
     */
    fun matchesPin(der: ByteArray?, pinnedHex: String?): Boolean {
        val pinned = fromHex(pinnedHex) ?: return false
        if (der == null) return false
        return same(sha256(der), pinned)
    }

    /** Constant-time comparison. */
    fun same(a: ByteArray, b: ByteArray): Boolean = MessageDigest.isEqual(a, b)
}

/**
 * `base64url(HMAC-SHA256(key = pairing code, msg = fingerprint bytes))`, the proof the PC attaches to a pairing
 * answer over TLS. The device recomputes it from the code the user typed and the certificate it actually saw.
 */
object CertProof {
    fun compute(code: String, fingerprint: ByteArray): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(code.toByteArray(Charsets.UTF_8), "HmacSHA256"))
        return Base64.getUrlEncoder().withoutPadding().encodeToString(mac.doFinal(fingerprint))
    }

    fun verify(code: String, fingerprint: ByteArray, proof: String?): Boolean {
        if (proof == null) return false
        return Fingerprint.same(
            compute(code, fingerprint).toByteArray(Charsets.UTF_8),
            proof.toByteArray(Charsets.UTF_8),
        )
    }
}
