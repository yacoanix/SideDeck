package io.github.yacoanix.sidedeck

import org.json.JSONObject
import java.io.IOException
import java.net.InetSocketAddress
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager

/** What the PC answered to a pairing request, or why it did not work. */
sealed class PairResult {
    data class Success(val token: String) : PairResult()
    object WrongCode : PairResult()
    data class Locked(val retryAfterSecs: Int) : PairResult()

    /** The answer's extra `certProof` did not fit (the PC was already authenticated by the tag): do not trust it. */
    object ProofMismatch : PairResult()

    /** The certificate is not the one the user was shown. */
    object CertificateChanged : PairResult()
    object Unreachable : PairResult()
}

/**
 * Pairing over TLS with a pinned fingerprint. The self-signed certificate is never trusted by chain: the trust
 * manager below only records or compares the SHA-256 of the leaf certificate.
 */
object WifiPairing {
    private const val TIMEOUT_MS = 5_000
    private const val MAX_RESPONSE = 4096

    /** Records the fingerprint of the server certificate; with [expected] set, rejects any other certificate. */
    private class PinTrust(private val expected: ByteArray?) : X509TrustManager {
        @Volatile
        var seen: ByteArray? = null

        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {
            throw CertificateException("no client certificates")
        }

        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            val leaf = chain.firstOrNull() ?: throw CertificateException("empty chain")
            val fp = Fingerprint.sha256(leaf.encoded)
            seen = fp
            if (expected != null && !MessageDigest.isEqual(fp, expected)) {
                throw CertificateException("certificate does not match the pinned fingerprint")
            }
        }

        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
    }

    private fun context(trust: PinTrust): SSLContext =
        SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), SecureRandom()) }

    /** A TLS context that accepts exactly the certificate with this SHA-256 and no other. */
    internal fun pinnedContext(fingerprint: ByteArray): SSLContext = context(PinTrust(fingerprint))

    /**
     * Connects once and returns the SHA-256 of the certificate the server presents, without sending anything.
     * The result is only shown to the user; nothing is trusted by it. Blocking.
     */
    fun fetchFingerprint(host: String, port: Int, timeoutMs: Int = TIMEOUT_MS): ByteArray? {
        val trust = PinTrust(null)
        return try {
            context(trust).socketFactory.createSocket().use { socket ->
                socket.connect(InetSocketAddress(host, port), timeoutMs)
                socket.soTimeout = timeoutMs
                (socket as SSLSocket).startHandshake()
            }
            trust.seen
        } catch (_: IOException) {
            null
        }
    }

    /**
     * Sends the pairing code over a connection pinned to [fingerprint]; the caller must have authenticated that
     * certificate with the pairing tag first ([PairInput.check]). Also verifies the answer's `certProof`. Nothing is
     * stored here. Blocking.
     */
    fun pair(host: String, port: Int, fingerprint: ByteArray, code: String, deviceName: String): PairResult {
        val trust = PinTrust(fingerprint)
        val connection = try {
            java.net.URL(PanelOrigin.wifiUrl(host, port) + "api/pair").openConnection() as HttpsURLConnection
        } catch (_: IOException) {
            return PairResult.Unreachable
        }
        return try {
            connection.sslSocketFactory = context(trust).socketFactory
            // The pin replaces the host name check: the server is identified by its certificate alone.
            connection.hostnameVerifier = javax.net.ssl.HostnameVerifier { _, _ -> true }
            connection.connectTimeout = TIMEOUT_MS
            connection.readTimeout = TIMEOUT_MS
            connection.instanceFollowRedirects = false
            connection.requestMethod = "POST"
            connection.doOutput = true
            connection.setRequestProperty("Content-Type", "application/json")
            val body = JSONObject().put("code", code).put("deviceName", deviceName).toString()
            connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
            val status = connection.responseCode
            val stream = if (status in 200..299) connection.inputStream else connection.errorStream
            val text = stream?.use { it.readNBytes(MAX_RESPONSE).toString(Charsets.UTF_8) } ?: ""
            interpret(status, text, code, fingerprint)
        } catch (e: javax.net.ssl.SSLException) {
            // The pinned trust manager refused the certificate (or the handshake failed).
            if (trust.seen != null && !MessageDigest.isEqual(trust.seen, fingerprint)) {
                PairResult.CertificateChanged
            } else {
                PairResult.Unreachable
            }
        } catch (_: IOException) {
            PairResult.Unreachable
        } finally {
            connection.disconnect()
        }
    }

    /** Turns the HTTP answer into a result, checking the proof. Pure, unit tested. */
    fun interpret(status: Int, body: String, code: String, fingerprint: ByteArray): PairResult {
        val json = try {
            JSONObject(body)
        } catch (_: Exception) {
            return PairResult.Unreachable
        }
        return when (status) {
            200 -> {
                val token = json.optString("token")
                if (token.isEmpty()) return PairResult.Unreachable
                if (!CertProof.verify(code, fingerprint, if (json.isNull("certProof")) null else json.optString("certProof"))) {
                    PairResult.ProofMismatch
                } else {
                    PairResult.Success(token)
                }
            }
            401 -> PairResult.WrongCode
            429 -> PairResult.Locked(json.optInt("retryAfterSecs", 30))
            else -> PairResult.Unreachable
        }
    }
}
