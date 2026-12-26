package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CertProofTest {
    /** Same vector as `cert_proof_known_vector` in src-tauri/src/security/mod.rs. */
    private val fingerprint = ByteArray(32) { it.toByte() }

    @Test
    fun matchesTheDesktopKnownVector() {
        assertEquals("wgxv5q-7DUR2Sz-CDTjMyAqnYFjmZRxzaYx8xMFntXo", CertProof.compute("123456", fingerprint))
    }

    @Test
    fun verifiesOnlyTheRightCodeAndCertificate() {
        val proof = CertProof.compute("123456", fingerprint)
        assertTrue(CertProof.verify("123456", fingerprint, proof))
        assertFalse(CertProof.verify("123457", fingerprint, proof))
        // A man in the middle presents another certificate: the fingerprint the device saw differs.
        assertFalse(CertProof.verify("123456", ByteArray(32), proof))
        assertFalse(CertProof.verify("123456", fingerprint, null))
        assertFalse(CertProof.verify("123456", fingerprint, ""))
        assertFalse(CertProof.verify("123456", fingerprint, proof.dropLast(1)))
    }

    @Test
    fun proofsDifferPerCode() {
        assertNotEquals(CertProof.compute("000000", fingerprint), CertProof.compute("000001", fingerprint))
    }
}
