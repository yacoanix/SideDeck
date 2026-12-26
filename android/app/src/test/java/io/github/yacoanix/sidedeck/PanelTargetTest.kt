package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelTargetTest {
    private val der = "the pinned certificate".toByteArray()
    private val pin = Fingerprint.toHex(Fingerprint.sha256(der))

    @Test
    fun usbTargetAllowsOnlyHttpsLoopbackOnItsPort() {
        val t = PanelTarget.usb(47130, pin, "tok")
        assertEquals("https://127.0.0.1:47130/", t.url)
        assertTrue(t.allows("https", "127.0.0.1", 47130))
        assertFalse(t.allows("https", "localhost", 47130))
        assertFalse(t.allows("http", "127.0.0.1", 47130))
        assertFalse(t.allows("https", "127.0.0.1", 47131))
        assertFalse(t.allows("https", "192.168.1.20", 47130))
    }

    @Test
    fun wifiTargetAllowsOnlyHttpsOnThePairedHost() {
        val t = PanelTarget.wifi("192.168.1.20", 47132, pin, "tok")
        assertEquals("https://192.168.1.20:47132/", t.url)
        assertTrue(t.allows("https", "192.168.1.20", 47132))
        assertFalse(t.allows("https", "127.0.0.1", 47132))
        assertFalse(t.allows("https", "192.168.1.21", 47132))
        assertFalse(t.allows("http", "192.168.1.20", 47132))
    }

    @Test
    fun onlyTheExactCertificateIsPinned() {
        val t = PanelTarget.usb(47130, pin, "tok")
        assertTrue(t.pins(der))
        // Another app answering on the loopback port presents another certificate.
        assertFalse(t.pins("another certificate".toByteArray()))
        assertFalse(t.pins(null))
        assertFalse(t.pins(ByteArray(0)))
    }

    @Test
    fun noPinMeansNothingMatches() {
        assertFalse(Fingerprint.matchesPin(der, null))
        assertFalse(Fingerprint.matchesPin(der, ""))
        assertFalse(Fingerprint.matchesPin(der, pin.dropLast(2)))
        assertFalse(PanelTarget.usb(47130, "", "tok").pins(der))
        assertTrue(Fingerprint.matchesPin(der, pin.uppercase()))
    }

    @Test
    fun theTokenIsNeverPrinted() {
        val t = PanelTarget.usb(47130, pin, "super-secret-token")
        assertFalse(t.toString().contains("super-secret-token"))
        assertFalse(PairedUsb(pin, "super-secret-token").toString().contains("super-secret-token"))
    }
}
