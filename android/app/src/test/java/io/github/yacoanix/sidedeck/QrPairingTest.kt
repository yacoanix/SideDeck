package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrPairingTest {
    private val wanted = ByteArray(32) { 1 }
    private val other = ByteArray(32) { 2 }
    private val loopback = "127.0.0.1:47130"
    private val lan1 = "10.0.0.1:47132"
    private val lan2 = "10.0.0.2:47132"

    private fun payload(vararg addresses: String) =
        QrPayload("123456", 47130, 47132, wanted, addresses.toList(), "PC")

    private fun reach(payload: QrPayload, answers: Map<String, ByteArray>, tried: MutableList<String>? = null) =
        QrPairing.probe(payload) { host, port ->
            tried?.add("$host:$port")
            answers["$host:$port"]
        }

    private val usbEndpoint = QrPairing.Endpoint("127.0.0.1", 47130)
    private fun lanEndpoint(host: String) = QrPairing.Endpoint(host, 47132)

    @Test
    fun usbOnly() {
        val payload = payload()
        val reach = reach(payload, mapOf(loopback to wanted))
        assertEquals(QrPairing.Reach(true, null, false), reach)
        for (startedUsb in listOf(true, false)) {
            assertEquals(
                QrPairing.Plan(47130, null, Prefs.MODE_USB, usbEndpoint),
                QrPairing.plan(payload, reach, startedUsb),
            )
        }
    }

    @Test
    fun wifiOnlyTakesTheFirstAddressThatMatches() {
        val payload = payload("10.0.0.1", "10.0.0.2", "10.0.0.3")
        val tried = mutableListOf<String>()
        val reach = reach(payload, mapOf(lan2 to wanted), tried)
        assertEquals(listOf(loopback, lan1, lan2), tried)
        assertEquals(QrPairing.Reach(false, "10.0.0.2", false), reach)
        for (startedUsb in listOf(true, false)) {
            assertEquals(
                QrPairing.Plan(null, lanEndpoint("10.0.0.2"), Prefs.MODE_WIFI, lanEndpoint("10.0.0.2")),
                QrPairing.plan(payload, reach, startedUsb),
            )
        }
    }

    @Test
    fun bothStoreBothAndTheStartingScreenDecidesTheMode() {
        val payload = payload("10.0.0.1")
        val reach = reach(payload, mapOf(loopback to wanted, lan1 to wanted))
        assertEquals(
            QrPairing.Plan(47130, lanEndpoint("10.0.0.1"), Prefs.MODE_USB, usbEndpoint),
            QrPairing.plan(payload, reach, true),
        )
        assertEquals(
            QrPairing.Plan(47130, lanEndpoint("10.0.0.1"), Prefs.MODE_WIFI, lanEndpoint("10.0.0.1")),
            QrPairing.plan(payload, reach, false),
        )
    }

    @Test
    fun aChannelWithAnotherCertificateIsNeverUsedNorStored() {
        val payload = payload("10.0.0.1")
        // Another app on the loopback port, the PC on the network.
        val onUsb = reach(payload, mapOf(loopback to other, lan1 to wanted))
        assertEquals(QrPairing.Reach(false, "10.0.0.1", true), onUsb)
        assertEquals(
            QrPairing.Plan(null, lanEndpoint("10.0.0.1"), Prefs.MODE_WIFI, lanEndpoint("10.0.0.1")),
            QrPairing.plan(payload, onUsb, true),
        )
        // And the other way round.
        val onLan = reach(payload, mapOf(loopback to wanted, lan1 to other))
        assertEquals(QrPairing.Reach(true, null, true), onLan)
        assertEquals(QrPairing.Plan(47130, null, Prefs.MODE_USB, usbEndpoint), QrPairing.plan(payload, onLan, false))
    }

    @Test
    fun mismatchEverywhereOrNothingAtAllLeavesNowhereToSendTheCode() {
        val payload = payload("10.0.0.1", "10.0.0.2")
        val mismatch = reach(payload, mapOf(loopback to other, lan1 to other))
        assertEquals(QrPairing.Reach(false, null, true), mismatch)
        val nothing = reach(payload, emptyMap())
        assertEquals(QrPairing.Reach(false, null, false), nothing)
        for (startedUsb in listOf(true, false)) {
            assertNull(QrPairing.plan(payload, mismatch, startedUsb))
            assertNull(QrPairing.plan(payload, nothing, startedUsb))
        }
    }
}
