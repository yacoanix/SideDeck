package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** End to end: the modules the Rust encoder draws, rendered as a grey camera frame, read back by the scanner. */
class QrDecoderTest {
    private val case = qrVectors().getJSONArray("valid")

    private fun rows(index: Int): List<String> {
        val rows = case.getJSONObject(index).getJSONArray("rows")
        return (0 until rows.length()).map(rows::getString)
    }

    /** A landscape frame with the symbol off centre, a quiet zone of 4 modules and low-ish contrast. */
    private fun frame(rows: List<String>, width: Int, height: Int, scale: Int, mirrored: Boolean = false): ByteArray {
        val out = ByteArray(width * height * 3 / 2) { 210.toByte() }
        val left = (width - rows.size * scale) / 3
        val top = (height - rows.size * scale) / 2
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, module ->
                if (module == '1') {
                    val column = if (mirrored) rows.size - 1 - x else x
                    for (dy in 0 until scale) {
                        val start = (top + y * scale + dy) * width + left + column * scale
                        out.fill(30, start, start + scale)
                    }
                }
            }
        }
        return out
    }

    @Test
    fun readsEveryVector() {
        val decoder = QrDecoder()
        for (i in 0 until case.length()) {
            val expected = case.getJSONObject(i).getString("payload")
            assertEquals(expected, decoder.decode(frame(rows(i), 1280, 720, 8), 1280, 720))
        }
    }

    @Test
    fun readsAMirroredFrontCameraImageAndASmallSymbol() {
        val decoder = QrDecoder()
        val expected = case.getJSONObject(0).getString("payload")
        assertEquals(expected, decoder.decode(frame(rows(0), 1280, 720, 8, mirrored = true), 1280, 720))
        assertEquals(expected, decoder.decode(frame(rows(0), 640, 480, 3), 640, 480))
    }

    @Test
    fun aFrameWithoutACodeGivesNothing() {
        val decoder = QrDecoder()
        assertNull(decoder.decode(ByteArray(640 * 480) { (it % 251).toByte() }, 640, 480))
        assertNull(decoder.decode(ByteArray(10), 640, 480))
    }
}
