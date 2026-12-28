package io.github.yacoanix.sidedeck

import org.json.JSONException
import org.json.JSONObject
import java.io.Closeable
import java.io.DataInputStream
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.net.ssl.SSLSocket

/**
 * The minimal WebSocket (RFC 6455) client of the waiting service: it authenticates with `"only":"power"` and
 * reads the PC lock state. TLS is pinned exactly as for pairing and the WebView: nothing, the token included,
 * is sent before the certificate matched. `Host` and `Origin` are what the panel page would send.
 *
 * An older PC ignores `only` and sends everything; all but `power` is read and thrown away.
 */
class PowerChannel(private val pc: PairedPc) : Closeable {
    enum class End {
        /** The network or the PC went away: try again later. */
        LOST,

        /** The PC refused the token: trying again is pointless. */
        REFUSED,
    }

    private val socketLock = Any()
    private var socket: SSLSocket? = null
    private var closed = false

    /** Connects and reports every `power` message until the connection ends. Blocking. */
    fun run(onPower: (locked: Boolean) -> Unit): End {
        val pin = Fingerprint.fromHex(pc.fingerprint) ?: return End.REFUSED
        return try {
            val ssl = WifiPairing.pinnedContext(pin).socketFactory.createSocket() as SSLSocket
            ssl.use {
                synchronized(socketLock) {
                    if (closed) return End.LOST
                    socket = it
                }
                it.connect(InetSocketAddress(pc.host, pc.port), CONNECT_TIMEOUT_MS)
                it.soTimeout = SILENCE_TIMEOUT_MS
                it.startHandshake()
                session(it.inputStream, it.outputStream, "${pc.host}:${pc.port}", pc.token, newKey(), onPower)
            }
        } catch (_: IOException) {
            End.LOST
        }
    }

    /** Ends [run] from another thread. */
    override fun close() {
        val open = synchronized(socketLock) {
            closed = true
            socket
        }
        // Closing a TLS socket writes to the network, which the main thread may not do.
        if (open != null) Thread { runCatching { open.close() } }.start()
    }

    companion object {
        private const val CONNECT_TIMEOUT_MS = 5_000

        /** The PC pings every 25 s (older ones send sensors every second). */
        private const val SILENCE_TIMEOUT_MS = 75_000
        private const val MAX_HEAD = 8 * 1024

        /** Larger messages (pictures from an older PC) are skipped; absurd ones end the connection. */
        private const val MAX_KEPT = 4 * 1024
        private const val MAX_FRAME = 1024 * 1024L
        private const val ACCEPT_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        private const val TEXT = 0x1
        private const val CLOSE = 0x8
        private const val PING = 0x9
        private const val PONG = 0xA
        private const val CLOSE_POLICY = 1008

        private val random = SecureRandom()

        private fun newKey(): String = Base64.getEncoder().encodeToString(ByteArray(16).also(random::nextBytes))

        fun acceptFor(key: String): String = Base64.getEncoder()
            .encodeToString(MessageDigest.getInstance("SHA-1").digest((key + ACCEPT_GUID).toByteArray(Charsets.US_ASCII)))

        /** The lock state of a `power` message, or null for anything else. */
        fun parsePower(text: String): Boolean? = try {
            val json = JSONObject(text)
            when {
                json.optString("type") != "power" -> null
                json.optString("screen") == "off" -> true
                json.optString("screen") == "on" -> false
                else -> null
            }
        } catch (_: JSONException) {
            null
        }

        /** The protocol over an established (pinned) connection. */
        fun session(
            input: InputStream,
            output: OutputStream,
            authority: String,
            token: String,
            key: String,
            onPower: (locked: Boolean) -> Unit,
        ): End {
            val request = "GET /ws HTTP/1.1\r\nHost: $authority\r\nOrigin: https://$authority\r\n" +
                "Upgrade: websocket\r\nConnection: Upgrade\r\n" +
                "Sec-WebSocket-Key: $key\r\nSec-WebSocket-Version: 13\r\n\r\n"
            output.write(request.toByteArray(Charsets.US_ASCII))
            output.flush()
            val head = readHead(input).split("\r\n")
            val accepted = head.any {
                it.substringBefore(':').equals("Sec-WebSocket-Accept", ignoreCase = true) &&
                    it.substringAfter(':').trim() == acceptFor(key)
            }
            if (!head.first().startsWith("HTTP/1.1 101") || !accepted) return End.LOST

            val hello = JSONObject().put("type", "hello").put("token", token).put("only", "power").toString()
            send(output, TEXT, hello.toByteArray(Charsets.UTF_8))

            val data = DataInputStream(input)
            while (true) {
                val first = data.readUnsignedByte()
                val second = data.readUnsignedByte()
                if (second and 0x80 != 0) throw IOException("masked frame from the server")
                val length = when (val short = second and 0x7f) {
                    126 -> data.readUnsignedShort().toLong()
                    127 -> data.readLong()
                    else -> short.toLong()
                }
                if (length < 0 || length > MAX_FRAME) throw IOException("frame too large")
                if (length > MAX_KEPT) {
                    skip(data, length)
                    continue
                }
                val payload = ByteArray(length.toInt()).also(data::readFully)
                when (first and 0x0f) {
                    TEXT -> if (first and 0x80 != 0) parsePower(payload.toString(Charsets.UTF_8))?.let(onPower)
                    PING -> send(output, PONG, payload)
                    CLOSE -> {
                        val code = if (payload.size >= 2) {
                            ((payload[0].toInt() and 0xff) shl 8) or (payload[1].toInt() and 0xff)
                        } else {
                            0
                        }
                        return if (code == CLOSE_POLICY) End.REFUSED else End.LOST
                    }
                }
            }
        }

        private fun readHead(input: InputStream): String {
            val head = StringBuilder()
            while (!head.endsWith("\r\n\r\n")) {
                val b = input.read()
                if (b < 0) throw EOFException()
                head.append(b.toChar())
                if (head.length > MAX_HEAD) throw IOException("response head too large")
            }
            return head.toString()
        }

        private fun skip(input: DataInputStream, length: Long) {
            val buffer = ByteArray(MAX_KEPT)
            var left = length
            while (left > 0) {
                val step = minOf(left, buffer.size.toLong()).toInt()
                input.readFully(buffer, 0, step)
                left -= step
            }
        }

        /** One masked client frame; the device only ever sends short ones (under 64 KiB). */
        private fun send(output: OutputStream, opcode: Int, payload: ByteArray) {
            val mask = ByteArray(4).also(random::nextBytes)
            val head = if (payload.size < 126) {
                byteArrayOf((0x80 or opcode).toByte(), (0x80 or payload.size).toByte())
            } else {
                byteArrayOf(
                    (0x80 or opcode).toByte(),
                    (0x80 or 126).toByte(),
                    (payload.size shr 8).toByte(),
                    payload.size.toByte(),
                )
            }
            val masked = ByteArray(payload.size) { (payload[it].toInt() xor mask[it % 4].toInt()).toByte() }
            output.write(head + mask + masked)
            output.flush()
        }
    }
}
