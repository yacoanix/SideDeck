package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class DiscoveryTest {
    private val fp = "ab".repeat(32)

    private fun parse(text: String, sender: String = "192.168.1.20") =
        text.toByteArray().let { Discovery.parseReply(it, it.size, sender) }

    @Test
    fun parsesAWellFormedReply() {
        val pc = parse("""{"type":"sidedeck","name":"DESKTOP-1","port":47132,"fp":"$fp"}""")
        assertNotNull(pc)
        assertEquals(FoundPc("192.168.1.20", "DESKTOP-1", 47132, fp), pc)
    }

    @Test
    fun ignoresJunk() {
        assertNull(parse("not json"))
        assertNull(parse(""))
        assertNull(parse("""{"type":"other","port":47132,"fp":"$fp"}"""))
        assertNull(parse("""{"type":"sidedeck","port":80,"fp":"$fp"}"""))
        assertNull(parse("""{"type":"sidedeck","port":47132,"fp":"abcd"}"""))
        assertNull(parse("""{"type":"sidedeck","port":47132}"""))
        assertNull(parse("""{"type":"sidedeck","port":47132,"fp":"$fp"}""", sender = "8.8.8.8"))
        assertNull(parse("""{"type":"sidedeck","port":47132,"fp":"$fp"}""", sender = "evil.com"))
        val big = """{"type":"sidedeck","port":47132,"fp":"$fp","pad":"${"x".repeat(600)}"}"""
        assertNull(parse(big))
        assertNull(Discovery.parseReply(ByteArray(4), 0, "192.168.1.20"))
    }

    @Test
    fun cleansTheName() {
        val pc = parse("""{"type":"sidedeck","name":"  Ga\u0007ming\nPC ","port":47132,"fp":"$fp"}""")
        assertEquals("GamingPC", pc?.name)
        val long = parse("""{"type":"sidedeck","name":"${"n".repeat(100)}","port":47132,"fp":"$fp"}""")
        assertEquals(32, long?.name?.length)
        assertEquals("192.168.1.20", parse("""{"type":"sidedeck","port":47132,"fp":"$fp"}""")?.name)
    }

    @Test
    fun requestMatchesWhatThePcAccepts() {
        assertEquals("""{"type":"discover","v":1}""", Discovery.REQUEST)
        assertEquals(47131, Discovery.UDP_PORT)
    }
}
