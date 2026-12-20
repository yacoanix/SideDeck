package io.github.yacoanix.sidedeck

/** Decides the window brightness override; kept free of Android types so it can be unit tested. */
object ScreenBrightness {
    /** Same value as `WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE`: follow the system brightness. */
    const val NONE = -1f

    /**
     * Darkest level that is not 0f: some devices treat 0f as "backlight fully off" and it can be hard to tell the
     * device is still awake. The black panel shows nothing anyway.
     */
    const val MINIMUM = 0.01f

    /**
     * Dim only while the panel itself asked to sleep (PC locked or disconnected) and the activity is in the
     * foreground showing that black panel. Native screens (waiting, pairing) are never dimmed.
     */
    fun target(panelAsleep: Boolean, panelVisible: Boolean, resumed: Boolean): Float =
        if (panelAsleep && panelVisible && resumed) MINIMUM else NONE
}
