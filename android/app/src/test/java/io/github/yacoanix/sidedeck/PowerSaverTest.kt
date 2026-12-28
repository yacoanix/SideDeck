package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PowerSaverTest {
    private val saver = PowerSaver()
    private var time = 0L

    /** Reads every half minute for [minutes]; true if the saver was on after any reading. */
    private fun run(minutes: Int, plugged: Int = USB, percent: Int = 50, current: Int? = null, full: Boolean = false): List<Boolean> =
        List(minutes * 2) {
            time += PowerSaver.SAMPLE_MS
            saver.add(BatteryReading(time, plugged, percent, full, current))
        }

    @Test
    fun `plugged in and draining saves only after some minutes`() {
        assertFalse(run(4, current = -227_000).any { it })
        assertTrue(run(2, current = -227_000).last())
    }

    @Test
    fun `a device that reports milliamperes counts the same`() {
        assertTrue(run(7, current = -227).last())
    }

    @Test
    fun `a charger that keeps up never saves`() {
        assertFalse(run(30, current = 500_000).any { it })
        assertFalse(run(30, current = -20_000).any { it })
    }

    @Test
    fun `without a current reading the falling level decides`() {
        assertFalse(run(6, percent = 50).any { it })
        assertTrue(run(1, percent = 49).last())
    }

    @Test
    fun `a rising level is not losing whatever the sign says`() {
        run(3, percent = 50, current = -200_000)
        run(3, percent = 51, current = -200_000)
        assertFalse(saver.saving)
    }

    @Test
    fun `it goes back only after a real gain`() {
        run(7, percent = 36, current = -227_000)
        // The saving balances the port: a little positive current is not enough to go back and drain again.
        assertTrue(run(10, percent = 36, current = 40_000).all { it })
        assertTrue(run(5, percent = 35, current = 40_000).all { it })
        assertTrue(run(5, percent = 36, current = 40_000).all { it })
        assertFalse(run(1, percent = 37, current = 40_000).last())
    }

    @Test
    fun `it does not flap right after going back`() {
        run(7, percent = 36, current = -227_000)
        run(1, percent = 38, current = -227_000)
        assertFalse(run(4, percent = 38, current = -227_000).any { it })
    }

    @Test
    fun `a strong charger ends it before the level moves`() {
        run(7, current = -227_000)
        val after = run(3, plugged = AC, current = 900_000)
        assertTrue(after.first())
        assertFalse(after.last())
    }

    @Test
    fun `a full battery ends it`() {
        run(7, percent = 99, current = -227_000)
        assertFalse(run(1, percent = 100, current = -227_000, full = true).last())
    }

    @Test
    fun `on battery it saves below the threshold with hysteresis`() {
        assertFalse(run(1, plugged = 0, percent = 31).last())
        assertTrue(run(1, plugged = 0, percent = 30).last())
        assertTrue(run(1, plugged = 0, percent = 34).last())
        assertEquals(false, run(1, plugged = 0, percent = 35).last())
    }

    @Test
    fun `plugging in a low tablet keeps saving until it gains`() {
        run(1, plugged = 0, percent = 20, current = -300_000)
        assertTrue(run(1, percent = 20, current = 40_000).last())
        assertFalse(run(1, percent = 22, current = 40_000).last())
    }

    @Test
    fun `a device with the opposite sign is read the right way once it was unplugged`() {
        run(1, plugged = 0, percent = 80, current = 300_000)
        assertFalse(run(10, percent = 80, current = -600_000).any { it })
        assertTrue(run(7, percent = 80, current = 227_000).last())
    }

    @Test
    fun `a long pause forgets the history`() {
        run(4, current = -227_000)
        time += 60 * 60_000L
        assertFalse(run(4, current = -227_000).any { it })
    }

    private companion object {
        const val AC = 1
        const val USB = 2
    }
}
