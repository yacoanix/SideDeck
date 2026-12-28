package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WakeLogicTest {
    @Test
    fun wakesOnlyOnTheStepFromLockedToUnlocked() {
        val decider = WakeDecider(lockSeenBefore = false)
        assertFalse(decider.onPower(false)) // the first message, PC unlocked
        assertFalse(decider.onPower(false)) // a reconnection, still unlocked
        assertFalse(decider.onPower(true)) // never while locked
        assertFalse(decider.onPower(true)) // a reconnection, still locked
        assertTrue(decider.onPower(false))
        assertFalse(decider.onPower(false)) // once
        assertFalse(decider.onPower(true))
        assertTrue(decider.onPower(false))
    }

    @Test
    fun aLockSeenBeforeListeningStillCounts() {
        assertTrue(WakeDecider(lockSeenBefore = true).onPower(false))
        val locked = WakeDecider(lockSeenBefore = true)
        assertFalse(locked.onPower(true))
        assertTrue(locked.onPower(false))
    }

    private fun starts(
        enabled: Boolean = true,
        wifi: Boolean = true,
        interactive: Boolean = false,
        leaving: Boolean = false,
        sincePause: Long = 100,
    ) = ListenPolicy.shouldStart(enabled, wifi, interactive, leaving, sincePause)

    @Test
    fun listensOnlyWhenTheScreenWentOffWithTheWifiPanelInFront() {
        assertTrue(starts())
        assertFalse(starts(enabled = false))
        assertFalse(starts(wifi = false))
        assertFalse(starts(interactive = true)) // another app or the home screen
        assertFalse(starts(leaving = true))
        // The panel had left the front long before: not this screen off.
        assertFalse(starts(sincePause = ListenPolicy.SAME_EVENT_MS + 1))
    }

    @Test
    fun onlyTheBatteryHasALimit() {
        assertNull(ListenPolicy.limitMs(plugged = true))
        assertEquals(ListenPolicy.BATTERY_LIMIT_MS, ListenPolicy.limitMs(plugged = false))
    }

    @Test
    fun theBackoffDoublesUpToItsCapAndResets() {
        val backoff = Backoff()
        assertEquals(listOf(1_000L, 2_000L, 4_000L, 8_000L, 16_000L, 30_000L, 30_000L), List(7) { backoff.next() })
        backoff.reset()
        assertEquals(Backoff.MIN_MS, backoff.next())
    }
}
