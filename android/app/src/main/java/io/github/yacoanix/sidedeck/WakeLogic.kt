package io.github.yacoanix.sidedeck

/** The decisions of the wake on unlock feature. No Android classes: unit tested. */

/**
 * Wakes on the step from locked to unlocked, once. It outlives reconnections, so a lock seen before the
 * network dropped still counts; a first or repeated "unlocked" alone never wakes.
 */
class WakeDecider(lockSeenBefore: Boolean) {
    private var lockSeen = lockSeenBefore

    /** Takes what the PC says; true when the screen has to be turned on now. */
    fun onPower(locked: Boolean): Boolean {
        val wake = lockSeen && !locked
        lockSeen = locked
        return wake
    }
}

object ListenPolicy {
    /** On battery the service gives up after this long: it keeps the processor awake. */
    const val BATTERY_LIMIT_MS = 2 * 60 * 60 * 1000L

    /** A stop this soon after the panel left the front is the same event (the screen going off). */
    const val SAME_EVENT_MS = 3_000L

    /**
     * Asked when the panel's activity stops: listen only if the screen went off while it was in front,
     * showing a PC paired over Wi-Fi.
     */
    fun shouldStart(
        enabled: Boolean,
        wifiTarget: Boolean,
        interactive: Boolean,
        leaving: Boolean,
        sincePauseMs: Long,
    ): Boolean = enabled && wifiTarget && !interactive && !leaving && sincePauseMs in 0..SAME_EVENT_MS

    /** How long the service may still run from now; null is no limit (on the charger). */
    fun limitMs(plugged: Boolean): Long? = if (plugged) null else BATTERY_LIMIT_MS
}

/** Pause before the next connection attempt: doubles from [MIN_MS] to [MAX_MS]. */
class Backoff {
    private var delay = MIN_MS

    fun next(): Long {
        val now = delay
        delay = (delay * 2).coerceAtMost(MAX_MS)
        return now
    }

    fun reset() {
        delay = MIN_MS
    }

    companion object {
        const val MIN_MS = 1_000L
        const val MAX_MS = 30_000L
    }
}
