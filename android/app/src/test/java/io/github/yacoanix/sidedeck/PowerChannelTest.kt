package io.github.yacoanix.sidedeck

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.EOFException

class PowerChannelTest {
    private val key = "dGhlIHNhbXBsZSBub25jZQ=="
    private val upgrade = "HTTP/1.1 101 Switching Protocols\r\nsec-websocket-accept: " +
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n"

    private fun frame(opcode: Int, payload: ByteArray): ByteArray {
        val head = if (payload.size < 126) {
            byteArrayOf((0x80 or opcode).toByte(), payload.size.toByte())
        } else {
            byteArrayOf((0x80 or opcode).toByte(), 126, (payload.size shr 8).toByte(), payload.size.toByte())
        }
        return head + payload
    }

    private fun text(value: String) = frame(1, value.toByteArray())

    private fun close(code: Int) = frame(8, byteArrayOf((code shr 8).toByte(), code.toByte()))

    /** The unmasked (opcode, payload) frames the device sent after its request head. */
    private fun sentFrames(sent: ByteArray): List<Pair<Int, String>> {
        var at = String(sent, Charsets.ISO_8859_1).indexOf("\r\n\r\n") + 4
        val frames = mutableListOf<Pair<Int, String>>()
        while (at < sent.size) {
            val opcode = sent[at].toInt() and 0x0f
            assertTrue("client frames are masked", sent[at + 1].toInt() and 0x80 != 0)
            var length = sent[at + 1].toInt() and 0x7f
            at += 2
            if (length == 126) {
                length = ((sent[at].toInt() and 0xff) shl 8) or (sent[at + 1].toInt() and 0xff)
                at += 2
            }
            val mask = sent.copyOfRange(at, at + 4)
            at += 4
            val payload = ByteArray(length) { (sent[at + it].toInt() xor mask[it % 4].toInt()).toByte() }
            at += length
            frames.add(opcode to String(payload))
        }
        return frames
    }

    private fun run(server: ByteArray, seen: MutableList<Boolean>, out: ByteArrayOutputStream) =
        PowerChannel.session(ByteArrayInputStream(server), out, "192.168.1.20:47132", "secret", key) { seen.add(it) }

    @Test
    fun authenticatesForPowerOnlyWithTheHostAndOriginOfThePanel() {
        val out = ByteArrayOutputStream()
        val seen = mutableListOf<Boolean>()
        val server = upgrade.toByteArray() +
            text("""{"type":"power","screen":"off"}""") +
            frame(9, "hi".toByteArray()) +
            // What an older PC also sends: ignored, pictures (large) skipped.
            text("""{"type":"sensors","data":{}}""") +
            text("x".repeat(6000)) +
            text("""{"type":"power","screen":"on"}""") +
            close(1001)
        assertEquals(PowerChannel.End.LOST, run(server, seen, out))
        assertEquals(listOf(true, false), seen)

        val head = String(out.toByteArray(), Charsets.ISO_8859_1).substringBefore("\r\n\r\n")
        assertTrue(head.startsWith("GET /ws HTTP/1.1\r\n"))
        assertTrue(head.contains("\r\nHost: 192.168.1.20:47132\r\n"))
        assertTrue(head.contains("\r\nOrigin: https://192.168.1.20:47132\r\n"))
        assertTrue("the token is never in the request head", !head.contains("secret"))

        val frames = sentFrames(out.toByteArray())
        val hello = JSONObject(frames[0].second)
        assertEquals("hello", hello.getString("type"))
        assertEquals("secret", hello.getString("token"))
        assertEquals("power", hello.getString("only"))
        // Besides the hello, only the pong: nothing that could press a button.
        assertEquals(listOf(10 to "hi"), frames.drop(1))
    }

    @Test
    fun aRefusedTokenIsNotRetried() {
        val server = upgrade.toByteArray() + close(1008)
        assertEquals(PowerChannel.End.REFUSED, run(server, mutableListOf(), ByteArrayOutputStream()))
    }

    @Test
    fun theTokenIsNotSentToSomethingThatDidNotUpgrade() {
        for (answer in listOf(
            "HTTP/1.1 403 Forbidden\r\n\r\n",
            "HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: wrong\r\n\r\n",
        )) {
            val out = ByteArrayOutputStream()
            assertEquals(PowerChannel.End.LOST, run(answer.toByteArray(), mutableListOf(), out))
            assertTrue(sentFrames(out.toByteArray()).isEmpty())
        }
    }

    @Test(expected = EOFException::class)
    fun aCutConnectionThrows() {
        run(upgrade.toByteArray(), mutableListOf(), ByteArrayOutputStream())
    }

    @Test
    fun onlyAWellFormedPowerMessageSaysAnything() {
        assertEquals(true, PowerChannel.parsePower("""{"type":"power","screen":"off"}"""))
        assertEquals(false, PowerChannel.parsePower("""{"type":"power","screen":"on"}"""))
        assertNull(PowerChannel.parsePower("""{"type":"power","screen":"dim"}"""))
        assertNull(PowerChannel.parsePower("""{"type":"state","screen":"on"}"""))
        assertNull(PowerChannel.parsePower("garbage"))
    }
}
