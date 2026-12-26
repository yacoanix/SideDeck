package io.github.yacoanix.sidedeck

import android.content.Context
import android.net.ConnectivityManager
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.SocketTimeoutException

/** A PC that answered the discovery broadcast. */
data class FoundPc(val host: String, val name: String, val port: Int, val fingerprint: String)

/** The UDP discovery protocol of the PC app (see docs/architecture.md). Parsing is pure and unit tested. */
object Discovery {
    const val UDP_PORT = 47131
    const val REQUEST = """{"type":"discover","v":1}"""
    private const val MAX_REPLY = 512
    private const val MAX_NAME = 32

    /** The reply of a PC, or null for anything that is not a well-formed SideDeck reply. */
    fun parseReply(data: ByteArray, length: Int, senderHost: String): FoundPc? {
        if (length <= 0 || length > MAX_REPLY) return null
        val json = try {
            JSONObject(String(data, 0, length, Charsets.UTF_8))
        } catch (_: Exception) {
            return null
        }
        if (json.optString("type") != "sidedeck") return null
        val port = json.optInt("port", -1)
        val fp = json.optString("fp")
        if (!PanelOrigin.isValidPort(port) || Fingerprint.fromHex(fp) == null) return null
        val host = PanelOrigin.privateIpv4(senderHost) ?: return null
        val name = json.optString("name").filter { !it.isISOControl() }.trim().take(MAX_NAME)
        return FoundPc(host, name.ifEmpty { host }, port, fp.lowercase())
    }

    /** Addresses to broadcast to: the limited broadcast and the directed broadcast of the active network. */
    private fun broadcastTargets(context: Context): List<InetAddress> {
        val targets = mutableListOf<InetAddress>(InetAddress.getByName("255.255.255.255"))
        try {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            val props = cm.getLinkProperties(cm.activeNetwork)
            props?.linkAddresses?.forEach { link ->
                val address = link.address
                if (address is Inet4Address && link.prefixLength in 1..30) {
                    val bits = address.address.fold(0) { acc, b -> (acc shl 8) or (b.toInt() and 0xff) }
                    val hostMask = (1 shl (32 - link.prefixLength)) - 1
                    val directed = bits or hostMask
                    targets += InetAddress.getByAddress(
                        byteArrayOf(
                            (directed ushr 24).toByte(), (directed ushr 16).toByte(),
                            (directed ushr 8).toByte(), directed.toByte(),
                        ),
                    )
                }
            }
        } catch (_: RuntimeException) {
            // Without the link properties the limited broadcast still works on most networks.
        }
        return targets
    }

    /**
     * Broadcasts a discovery request and reports each distinct PC until [timeoutMs] has passed. Blocking:
     * call it from a background thread. [onFound] runs on that thread.
     */
    fun search(context: Context, timeoutMs: Int, onFound: (FoundPc) -> Unit) {
        val request = REQUEST.toByteArray(Charsets.UTF_8)
        val seen = mutableSetOf<String>()
        DatagramSocket().use { socket ->
            socket.broadcast = true
            val deadline = System.currentTimeMillis() + timeoutMs
            var nextSend = 0L
            val buf = ByteArray(MAX_REPLY + 1)
            val targets = broadcastTargets(context)
            while (true) {
                val now = System.currentTimeMillis()
                if (now >= deadline) break
                if (now >= nextSend) {
                    for (target in targets) {
                        try {
                            socket.send(DatagramPacket(request, request.size, target, UDP_PORT))
                        } catch (_: java.io.IOException) {
                            // This target is unreachable (no route); the others may work.
                        }
                    }
                    nextSend = now + RESEND_MS
                }
                socket.soTimeout = (minOf(nextSend, deadline) - now).toInt().coerceAtLeast(1)
                val packet = DatagramPacket(buf, buf.size)
                try {
                    socket.receive(packet)
                } catch (_: SocketTimeoutException) {
                    continue
                }
                val host = packet.address.hostAddress ?: continue
                val found = parseReply(buf, packet.length, host) ?: continue
                if (seen.add(found.host + ":" + found.port)) onFound(found)
            }
        }
    }

    private const val RESEND_MS = 700L
}
