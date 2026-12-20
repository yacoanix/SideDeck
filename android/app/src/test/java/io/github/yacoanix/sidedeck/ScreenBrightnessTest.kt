package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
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
}
