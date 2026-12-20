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

/**
 * Short tag the user types together with the pairing code so the tablet can authenticate the PC before it sends
 * the code: the first 20 bits of `HMAC-SHA256(key = code, msg = "sidedeck-pair-tag-v1" || fingerprint)` as four
 * Crockford base32 characters. Same function as `pair_tag` in src-tauri/src/security/mod.rs (shared test vectors).
 */
object PairTag {
    private const val ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
    private val DOMAIN = "sidedeck-pair-tag-v1".toByteArray(Charsets.US_ASCII)
    const val CODE_LENGTH = 6
    const val TAG_LENGTH = 4

    fun compute(code: String, fingerprint: ByteArray): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(code.toByteArray(Charsets.UTF_8), "HmacSHA256"))
        val out = mac.doFinal(DOMAIN + fingerprint)
        val bits = ((out[0].toInt() and 0xff) shl 12) or ((out[1].toInt() and 0xff) shl 4) or ((out[2].toInt() and 0xff) ushr 4)
        return (0 until TAG_LENGTH).map { ALPHABET[(bits shr (15 - 5 * it)) and 31] }.joinToString("")
    }
}

/** What the user typed in the pairing field, checked against the certificate the PC presented. */
sealed class PairInputCheck {
    /** Not six digits followed by four tag characters. */
    object Malformed : PairInputCheck()

    /** The tag does not fit this certificate: not the user's PC, or a typo. The code must not be sent. */
    object TagMismatch : PairInputCheck()

    /** The PC proved it knows the code; [code] may be sent over the connection pinned to that certificate. */
    data class Authenticated(val code: String) : PairInputCheck()
}

object PairInput {
    /**
     * Splits `123456K7QF` (also `123456-K7QF`, lowercase, with spaces, Crockford aliases I/L -> 1, O -> 0) into the
     * six-digit code and the four-character tag, or null when it is not that shape.
     */
    fun parse(input: String): Pair<String, String>? {
        val clean = input.uppercase().filter { it != ' ' && it != '-' && !it.isWhitespace() }
            .map { when (it) { 'I', 'L' -> '1'; 'O' -> '0'; else -> it } }
            .joinToString("")
        if (clean.length != PairTag.CODE_LENGTH + PairTag.TAG_LENGTH) return null
        val code = clean.substring(0, PairTag.CODE_LENGTH)
        val tag = clean.substring(PairTag.CODE_LENGTH)
        if (!code.all { it in '0'..'9' }) return null
        if (!tag.all { it in "0123456789ABCDEFGHJKMNPQRSTVWXYZ" }) return null
        return code to tag
    }

    /** Authenticates the PC that presented [fingerprint]: the code is only released when the typed tag matches. */
    fun check(input: String, fingerprint: ByteArray): PairInputCheck {
        val (code, tag) = parse(input) ?: return PairInputCheck.Malformed
        val expected = PairTag.compute(code, fingerprint)
        return if (Fingerprint.same(expected.toByteArray(Charsets.US_ASCII), tag.toByteArray(Charsets.US_ASCII))) {
            PairInputCheck.Authenticated(code)
        } else {
            PairInputCheck.TagMismatch
        }
    }
}
