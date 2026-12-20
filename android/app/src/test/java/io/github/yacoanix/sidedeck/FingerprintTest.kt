package io.github.yacoanix.sidedeck

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FingerprintTest {
    private val hex = "abcd0123".repeat(8)

    @Test
    fun sha256OfAKnownInput() {
        assertEquals(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            Fingerprint.toHex(Fingerprint.sha256("abc".toByteArray())),
        )
    }

    @Test
    fun hexRoundTripsAndRejectsGarbage() {
        val bytes = Fingerprint.fromHex(hex)!!
        assertEquals(32, bytes.size)
        assertEquals(hex, Fingerprint.toHex(bytes))
        assertArrayEquals(bytes, Fingerprint.fromHex(hex.uppercase()))
        assertNull(Fingerprint.fromHex(null))
        assertNull(Fingerprint.fromHex(hex.dropLast(1)))
        assertNull(Fingerprint.fromHex(hex + "00"))
        assertNull(Fingerprint.fromHex("zz" + hex.drop(2)))
    }

    @Test
    fun formatsInGroupsOfFourLikeTheEditor() {
        assertEquals("ABCD 0123", Fingerprint.display(hex, 2))
        assertEquals(16, Fingerprint.display(hex).split(' ').size)
        assertEquals("ABCD 0123 ABCD 0123", Fingerprint.display(hex, 4))
    }

    @Test
    fun comparesInConstantTimeSemantics() {
        val a = Fingerprint.fromHex(hex)!!
        assertTrue(Fingerprint.same(a, a.copyOf()))
        assertFalse(Fingerprint.same(a, ByteArray(32)))
        assertFalse(Fingerprint.same(a, a.copyOf(31)))
    }
}
