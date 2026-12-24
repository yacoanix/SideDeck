package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

/** What a scanned pairing writes to the preferences. */
class ScannedStorageTest {
    private val usb = QrPairing.Endpoint("127.0.0.1", 50001)
    private val wifi = QrPairing.Endpoint("10.0.0.1", 47132)
    private val both = QrPairing.Plan(50001, wifi, Prefs.MODE_USB, usb)
    private val seal = { slot: String, _: String -> "sealed-$slot" }

    private fun entries(plan: QrPairing.Plan) = Prefs.scannedEntries(plan, "ab", "secret", seal)

    @Test
    fun usbOnlyWritesTheUsbSlotPortAndMode() {
        assertEquals(
            mapOf("mode" to "usb", "port" to 50001, "usb_fp" to "ab", "usb_token" to "sealed-usb"),
            entries(QrPairing.Plan(50001, null, Prefs.MODE_USB, usb)),
        )
    }

    @Test
    fun wifiOnlyLeavesThePortAndTheUsbSlotAlone() {
        assertEquals(
            mapOf(
                "mode" to "wifi", "wifi_host" to "10.0.0.1", "wifi_port" to 47132,
                "wifi_fp" to "ab", "wifi_token" to "sealed-wifi",
            ),
            entries(QrPairing.Plan(null, wifi, Prefs.MODE_WIFI, wifi)),
        )
    }

    @Test
    fun bothSlotsAreSealedSeparatelyAndTheTokenIsNeverInTheClear() {
        val written = entries(both)!!
        assertEquals("sealed-usb", written["usb_token"])
        assertEquals("sealed-wifi", written["wifi_token"])
        assertFalse(written.values.contains("secret"))
    }

    @Test
    fun aSealingFailureOnEitherSlotWritesNothing() {
        for (broken in listOf("usb", "wifi")) {
            assertNull(Prefs.scannedEntries(both, "ab", "secret") { slot, _ -> if (slot == broken) null else "x" })
        }
    }
}
