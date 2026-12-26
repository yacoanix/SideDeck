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

    /** Lowest fixed level the PC can ask for, in percent: the screen must stay readable. */
    const val MIN_PERCENT = 10

    /** The level asked for through the bridge: negative means the device's own (null), else clamped. */
    fun percent(requested: Int): Int? = if (requested < 0) null else requested.coerceIn(MIN_PERCENT, 100)

    /**
     * Dim only while the panel itself asked to sleep (PC locked) and the activity is in the foreground showing
     * that black panel; native screens (waiting, pairing) are never dimmed. Otherwise the level chosen on the PC
     * ([fixed], in percent) applies, or the system brightness when there is none.
     */
    fun target(panelAsleep: Boolean, panelVisible: Boolean, resumed: Boolean, fixed: Int? = null): Float = when {
        !resumed -> NONE
        panelAsleep && panelVisible -> MINIMUM
        else -> fixed?.let(::percent)?.let { it / 100f } ?: NONE
    }
}
