package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScreenBrightnessTest {
    @Test
    fun dimsOnlyWhenAsleepVisibleAndResumed() {
        assertEquals(ScreenBrightness.MINIMUM, ScreenBrightness.target(true, true, true), 0f)
    }

    @Test
    fun neverDimsNativeScreens() {
        assertEquals(ScreenBrightness.NONE, ScreenBrightness.target(true, false, true), 0f)
    }

    @Test
    fun restoresWhenAwakeOrPaused() {
        assertEquals(ScreenBrightness.NONE, ScreenBrightness.target(false, true, true), 0f)
        assertEquals(ScreenBrightness.NONE, ScreenBrightness.target(true, true, false), 0f)
    }

    @Test
    fun usesTheFixedLevelOnThePanelAndOnNativeScreens() {
        assertEquals(0.6f, ScreenBrightness.target(false, true, true, 60), 0f)
        assertEquals(0.6f, ScreenBrightness.target(false, false, true, 60), 0f)
        assertEquals(0.6f, ScreenBrightness.target(true, false, true, 60), 0f)
    }

    @Test
    fun dimmingWhileThePcIsLockedWinsAndAPausedActivityHasNoOverride() {
        assertEquals(ScreenBrightness.MINIMUM, ScreenBrightness.target(true, true, true, 80), 0f)
        assertEquals(ScreenBrightness.NONE, ScreenBrightness.target(false, true, false, 80), 0f)
    }

    @Test
    fun clampsWhatTheBridgeAsksFor() {
        assertNull(ScreenBrightness.percent(-1))
        assertNull(ScreenBrightness.percent(Int.MIN_VALUE))
        assertEquals(10, ScreenBrightness.percent(0))
        assertEquals(10, ScreenBrightness.percent(9))
        assertEquals(55, ScreenBrightness.percent(55))
        assertEquals(100, ScreenBrightness.percent(Int.MAX_VALUE))
        assertEquals(0.1f, ScreenBrightness.target(false, true, true, 1), 0f)
    }
}
