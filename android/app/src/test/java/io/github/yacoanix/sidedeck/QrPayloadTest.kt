package io.github.yacoanix.sidedeck

import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import java.io.File

/** Vectors shared with the Rust encoder (`security::qr`). */
internal fun qrVectors() = JSONObject(File("../../src-tauri/src/testdata/qr-pairing-v2.json").readText(Charsets.UTF_8))

class QrPayloadTest {
    private val vectors = qrVectors()
    private val fingerprint = Fingerprint.fromHex(vectors.getString("fingerprint"))!!

    @Test
    fun readsWhatThePcWrites() {
        val valid = vectors.getJSONArray("valid")
        for (i in 0 until valid.length()) {
            val case = valid.getJSONObject(i)
            val payload = (QrPayload.parse(case.getString("payload")) as QrResult.Valid).payload
            val addresses = case.getJSONArray("addresses")
            assertEquals(case.getString("code"), payload.code)
            assertEquals(case.getInt("usbPort"), payload.usbPort)
            assertEquals(case.getInt("lanPort"), payload.lanPort)
            assertEquals(case.getString("name"), payload.name)
            assertEquals((0 until addresses.length()).map(addresses::getString), payload.addresses)
            assertArrayEquals(fingerprint, payload.fingerprint)
            assertFalse(payload.toString().contains(payload.code))
        }
    }

    @Test
    fun rejectsEverythingElse() {
        val invalid = vectors.getJSONArray("invalid")
        val names = mapOf(
            QrResult.NotSideDeck to "notSideDeck",
            QrResult.NewerVersion to "newerVersion",
            QrResult.Malformed to "malformed",
        )
        for (i in 0 until invalid.length()) {
            val case = invalid.getJSONObject(i)
            val result = QrPayload.parse(case.getString("payload"))
            assertEquals(case.getString("case"), case.getString("reason"), names[result])
        }
    }
}
