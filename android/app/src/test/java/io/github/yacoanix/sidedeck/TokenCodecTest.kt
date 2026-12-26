package io.github.yacoanix.sidedeck

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TokenCodecTest {
    private val iv = ByteArray(TokenVault.IV_BYTES) { it.toByte() }
    private val ct = ByteArray(40) { (it * 3).toByte() }

    @Test
    fun roundTrips() {
        val text = TokenCodec.encode(iv, ct)
        assertTrue(TokenCodec.isSealed(text))
        val (decodedIv, decodedCt) = TokenCodec.decode(text)!!
        assertArrayEquals(iv, decodedIv)
        assertArrayEquals(ct, decodedCt)
    }

    @Test
    fun aPlainTokenIsNotSealed() {
        // An old plaintext token is recognised so it can be sealed in place.
        assertFalse(TokenCodec.isSealed("Zm9vYmFy"))
        assertNull(TokenCodec.decode("Zm9vYmFy"))
    }

    @Test
    fun rejectsMalformedValues() {
        assertNull(TokenCodec.decode("v1:"))
        assertNull(TokenCodec.decode("v1:abc"))
        assertNull(TokenCodec.decode("v1:!!!:???"))
        assertNull(TokenCodec.decode("v1:a:b:c"))
        // Wrong IV length.
        assertNull(TokenCodec.decode(TokenCodec.encode(ByteArray(3), ct)))
        // Empty ciphertext.
        assertNull(TokenCodec.decode(TokenCodec.encode(iv, ByteArray(0))))
        assertNotNull(TokenCodec.decode(TokenCodec.encode(iv, ct)))
    }
}
