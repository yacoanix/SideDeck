package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Test

class FrameBoostTest {
    /** A handler with a clock the test moves. */
    private class FakeTimer : FrameBoost.Timer {
        private var now = 0L
        private val due = LinkedHashMap<Runnable, Long>()

        override fun schedule(task: Runnable, delayMs: Long) {
            due[task] = now + delayMs
        }

        override fun cancel(task: Runnable) {
            due.remove(task)
        }

        fun advance(ms: Long) {
            val end = now + ms
            while (true) {
                val next = due.entries.filter { it.value <= end }.minByOrNull { it.value } ?: break
                val task = next.key
                now = next.value
                due.remove(task)
                task.run()
            }
            now = end
        }
    }

    private val timer = FakeTimer()
    private val changes = mutableListOf<Boolean>()
    private val boost = FrameBoost(timer) { changes.add(it) }

    @Test
    fun aTouchLiftsTheCapAtOnceAndItReturnsShortlyAfterTheFingerLeaves() {
        boost.touchStarted()
        assertEquals(listOf(true), changes)
        timer.advance(10_000)
        assertEquals(listOf(true), changes)
        boost.touchEnded()
        timer.advance(FrameBoost.RELEASE_MS - 1)
        assertEquals(listOf(true), changes)
        timer.advance(1)
        assertEquals(listOf(true, false), changes)
    }

    @Test
    fun touchesInQuickSuccessionUpdateTheWindowOnlyOnce() {
        repeat(3) {
            boost.touchStarted()
            boost.touchEnded()
            timer.advance(FrameBoost.RELEASE_MS / 2)
        }
        assertEquals(listOf(true), changes)
        timer.advance(FrameBoost.RELEASE_MS)
        assertEquals(listOf(true, false), changes)
    }

    @Test
    fun theCapStaysLiftedUntilBothTheTouchAndTheSlideHaveEnded() {
        boost.touchStarted()
        boost.slide(true)
        boost.touchEnded()
        timer.advance(FrameBoost.RELEASE_MS)
        assertEquals(listOf(true), changes)
        boost.slide(false)
        timer.advance(FrameBoost.RELEASE_MS)
        assertEquals(listOf(true, false), changes)
    }

    @Test
    fun aSlideThatIsNeverReportedFinishedTimesOut() {
        boost.slide(true)
        timer.advance(FrameBoost.SLIDE_MAX_MS + FrameBoost.RELEASE_MS - 1)
        assertEquals(listOf(true), changes)
        timer.advance(1)
        assertEquals(listOf(true, false), changes)
    }

    @Test
    fun aStraySlideEndAndAStrayTouchEndDoNothing() {
        boost.slide(false)
        boost.touchEnded()
        timer.advance(10_000)
        assertEquals(emptyList<Boolean>(), changes)
    }

    @Test
    fun resetCapsAtOnceAndDropsWhatWasPending() {
        boost.touchStarted()
        boost.slide(true)
        boost.reset()
        assertEquals(listOf(true, false), changes)
        timer.advance(10_000)
        boost.touchEnded()
        boost.slide(false)
        assertEquals(listOf(true, false), changes)
    }
}
