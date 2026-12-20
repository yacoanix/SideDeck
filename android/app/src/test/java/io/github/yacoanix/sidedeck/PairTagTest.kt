package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairTagTest {
    private val fingerprint = ByteArray(32) { it.toByte() }

    /** Same vectors as `pair_tag_known_vectors` in src-tauri/src/security/mod.rs. */
    @Test
    fun matchesTheDesktopKnownVectors() {
        assertEquals("PWN5", PairTag.compute("123456", fingerprint))
        assertEquals("KJEB", PairTag.compute("123457", fingerprint))
        assertEquals("RCYG", PairTag.compute("000000", fingerprint))
        assertEquals("HY6C", PairTag.compute("123456", ByteArray(32)))
    }

    @Test
    fun parseNormalizesTheInput() {
        val expected = "123456" to "PWN5"
        assertEquals(expected, PairInput.parse("123456PWN5"))
        assertEquals(expected, PairInput.parse("123456-PWN5"))
        assertEquals(expected, PairInput.parse(" 123 456 - pwn5 "))
        assertEquals("100000" to "0121", PairInput.parse("1OOOOO-oi2l"))
    }

    @Test
    fun parseRejectsOtherShapes() {
        assertNull(PairInput.parse(""))
        assertNull(PairInput.parse("12345PWN5"))
        assertNull(PairInput.parse("123456PWN"))
        assertNull(PairInput.parse("123456PWN55"))
        assertNull(PairInput.parse("12345XPWN5"))
        // U is not in the Crockford alphabet.
        assertNull(PairInput.parse("123456PWNU"))
    }

    @Test
    fun theCodeIsOnlyReleasedWhenTheTagFitsTheCertificate() {
        assertEquals(PairInputCheck.Authenticated("123456"), PairInput.check("123456-PWN5", fingerprint))
        assertEquals(PairInputCheck.Authenticated("123456"), PairInput.check("123456 pwn5", fingerprint))
        // An impostor serves its own certificate: the tag the real PC derived does not fit it.
        assertEquals(PairInputCheck.TagMismatch, PairInput.check("123456-PWN5", ByteArray(32)))
        // A typo in the code or in the tag.
        assertEquals(PairInputCheck.TagMismatch, PairInput.check("123457-PWN5", fingerprint))
        assertEquals(PairInputCheck.TagMismatch, PairInput.check("123456-PWN6", fingerprint))
        assertEquals(PairInputCheck.Malformed, PairInput.check("123456", fingerprint))
    }
}
