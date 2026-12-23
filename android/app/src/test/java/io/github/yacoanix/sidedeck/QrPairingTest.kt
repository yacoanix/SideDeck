package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Test

class QrPairingTest {
    private val wanted = ByteArray(32) { 1 }
    private val other = ByteArray(32) { 2 }

    @Test
    fun takesTheFirstAddressWithTheCertificateInTheQr() {
        val tried = mutableListOf<String>()
        val found = QrPairing.locate(listOf("10.0.0.1", "10.0.0.2", "10.0.0.3"), wanted) {
            tried += it
            when (it) {
                "10.0.0.1" -> null
                else -> wanted
            }
        }
        assertEquals(QrPairing.Target.Found("10.0.0.2"), found)
        assertEquals(listOf("10.0.0.1", "10.0.0.2"), tried)
    }

    @Test
    fun anotherCertificateNeverMatches() {
        assertEquals(QrPairing.Target.Mismatch, QrPairing.locate(listOf("10.0.0.1", "10.0.0.2"), wanted) {
            if (it == "10.0.0.1") other else null
        })
        assertEquals(QrPairing.Target.Unreachable, QrPairing.locate(listOf("10.0.0.1"), wanted) { null })
    }
}
