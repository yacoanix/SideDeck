package io.github.yacoanix.sidedeck

/**
 * Decides when the render-rate cap is lifted: while a finger is on the screen or the panel says a page is sliding,
 * and for [RELEASE_MS] after the last of those ended. A panel that never says the slide ended is cut off after
 * [SLIDE_MAX_MS], so the cap always comes back. Not thread safe: call it from the UI thread. Pure Kotlin, unit
 * tested; [apply] is only called when the answer changes (each window update costs a relayout).
 */
class FrameBoost(private val timer: Timer, private val apply: (boosted: Boolean) -> Unit) {
    /** The part of `android.os.Handler` this needs. */
    interface Timer {
        fun schedule(task: Runnable, delayMs: Long)
        fun cancel(task: Runnable)
    }

    private var touching = false
    private var sliding = false
    private var boosted = false

    private val release = Runnable { set(false) }
    private val slideTimeout = Runnable {
        sliding = false
        settle()
    }

    fun touchStarted() {
        touching = true
        timer.cancel(release)
        set(true)
    }

    /** The last finger left the screen (or the gesture was cancelled). */
    fun touchEnded() {
        if (!touching) return
        touching = false
        settle()
    }

    /** The panel started or finished moving a page without necessarily being touched. */
    fun slide(moving: Boolean) {
        if (!moving && !sliding) return
        sliding = moving
        timer.cancel(slideTimeout)
        if (moving) {
            timer.cancel(release)
            timer.schedule(slideTimeout, SLIDE_MAX_MS)
            set(true)
        } else {
            settle()
        }
    }

    /** Caps at once and forgets everything (the activity is leaving the screen). */
    fun reset() {
        timer.cancel(release)
        timer.cancel(slideTimeout)
        touching = false
        sliding = false
        set(false)
    }

    private fun settle() {
        if (touching || sliding) return
        timer.cancel(release)
        timer.schedule(release, RELEASE_MS)
    }

    private fun set(on: Boolean) {
        if (boosted == on) return
        boosted = on
        apply(on)
    }

    companion object {
        const val RELEASE_MS = 600L
        const val SLIDE_MAX_MS = 2_000L
    }
}
