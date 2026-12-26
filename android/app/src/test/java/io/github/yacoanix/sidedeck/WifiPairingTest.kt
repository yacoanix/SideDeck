package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WifiPairingTest {
    private val fp = ByteArray(32) { it.toByte() }
    private val good = CertProof.compute("123456", fp)

    @Test
    fun acceptsAnAnswerWhoseProofMatches() {
        val result = WifiPairing.interpret(200, """{"token":"tok","deviceId":"d","certProof":"$good"}""", "123456", fp)
        assertEquals(PairResult.Success("tok"), result)
    }

    @Test
    fun aMissingOrWrongProofAbortsPairing() {
        val noProof = WifiPairing.interpret(200, """{"token":"tok","deviceId":"d"}""", "123456", fp)
        assertEquals(PairResult.ProofMismatch, noProof)
        val wrong = WifiPairing.interpret(200, """{"token":"tok","certProof":"${CertProof.compute("654321", fp)}"}""", "123456", fp)
        assertEquals(PairResult.ProofMismatch, wrong)
        // The proof of the real server over another certificate does not verify against the one that was seen.
        val other = WifiPairing.interpret(200, """{"token":"tok","certProof":"$good"}""", "123456", ByteArray(32))
        assertEquals(PairResult.ProofMismatch, other)
        val jsonNull = WifiPairing.interpret(200, """{"token":"tok","certProof":null}""", "123456", fp)
        assertEquals(PairResult.ProofMismatch, jsonNull)
    }

    @Test
    fun mapsTheErrorStatuses() {
        assertEquals(PairResult.WrongCode, WifiPairing.interpret(401, """{"error":"invalid_code"}""", "1", fp))
        assertEquals(PairResult.Locked(12), WifiPairing.interpret(429, """{"error":"locked","retryAfterSecs":12}""", "1", fp))
        assertEquals(PairResult.Unreachable, WifiPairing.interpret(500, """{"error":"internal"}""", "1", fp))
        assertEquals(PairResult.Unreachable, WifiPairing.interpret(200, "garbage", "1", fp))
        assertEquals(PairResult.Unreachable, WifiPairing.interpret(200, """{"certProof":"$good"}""", "123456", fp))
        assertTrue(WifiPairing.interpret(403, "forbidden", "1", fp) is PairResult.Unreachable)
    }
}
