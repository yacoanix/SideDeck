package io.github.yacoanix.sidedeck

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Text format of a sealed token: `v1:<base64url iv>:<base64url ciphertext>`. Pure, unit tested. */
object TokenCodec {
    private const val PREFIX = "v1:"

    fun isSealed(text: String): Boolean = text.startsWith(PREFIX)

    fun encode(iv: ByteArray, ciphertext: ByteArray): String {
        val b64 = Base64.getUrlEncoder().withoutPadding()
        return PREFIX + b64.encodeToString(iv) + ":" + b64.encodeToString(ciphertext)
    }

    /** The IV and the ciphertext of a sealed token, or null when [text] is not one. */
    fun decode(text: String): Pair<ByteArray, ByteArray>? {
        if (!isSealed(text)) return null
        val parts = text.removePrefix(PREFIX).split(':')
        if (parts.size != 2) return null
        return try {
            val b64 = Base64.getUrlDecoder()
            val iv = b64.decode(parts[0])
            val ct = b64.decode(parts[1])
            if (iv.size == TokenVault.IV_BYTES && ct.isNotEmpty()) iv to ct else null
        } catch (_: IllegalArgumentException) {
            null
        }
    }
}

/**
 * Encrypts device tokens with an AES-256-GCM key that lives in the Android Keystore (hardware-backed where the
 * device has it, and never exportable), so the stored text is useless without this app on this device. The slot
 * name is bound as additional authenticated data: a token sealed for one slot does not open in another.
 *
 * Only the Android framework is used (no AndroidX dependency). Every failure returns null: the caller treats
 * that as "not paired" rather than falling back to storing the token in the clear.
 */
object TokenVault {
    const val IV_BYTES = 12
    private const val PROVIDER = "AndroidKeyStore"
    private const val ALIAS = "sidedeck_token_key"
    private const val TAG_BITS = 128

    private fun key(): SecretKey? = try {
        val store = KeyStore.getInstance(PROVIDER).apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey) ?: KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
            .apply {
                init(
                    KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .setKeySize(256)
                        .build(),
                )
            }.generateKey()
    } catch (_: GeneralSecurityException) {
        null
    } catch (_: IOException) {
        null
    } catch (_: RuntimeException) {
        null // some devices throw unchecked exceptions from a broken Keystore
    }

    /** The sealed form of [token] for [slot], or null when the Keystore is unusable. */
    fun seal(slot: String, token: String): String? {
        val key = key() ?: return null
        return try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(slot.toByteArray(Charsets.UTF_8))
            val ct = cipher.doFinal(token.toByteArray(Charsets.UTF_8))
            TokenCodec.encode(cipher.iv, ct)
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: RuntimeException) {
            null
        }
    }

    /** The token behind [sealed] for [slot], or null when it was tampered with, moved or the key is gone. */
    fun open(slot: String, sealed: String): String? {
        val (iv, ct) = TokenCodec.decode(sealed) ?: return null
        val key = key() ?: return null
        return try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, iv))
            cipher.updateAAD(slot.toByteArray(Charsets.UTF_8))
            String(cipher.doFinal(ct), Charsets.UTF_8)
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: RuntimeException) {
            null
        }
    }
}
