package io.github.yacoanix.sidedeck

/** One look at the battery. [currentRaw] is `BATTERY_PROPERTY_CURRENT_NOW` as the device gives it, or null. */
data class BatteryReading(
    val timeMs: Long,
    /** `EXTRA_PLUGGED`: 0 on battery, otherwise the kind of source. */
    val plugged: Int,
    val percent: Int,
    val full: Boolean,
    val currentRaw: Int?,
)

/**
 * Decides when the panel should draw less often: plugged in but still losing charge (some PC ports give less than
 * the screen takes), or on battery below [LOW_PERCENT]. It goes back once charge is really gained.
 *
 * Not every device reports the current, and neither its unit nor its sign is the same everywhere, so the level
 * has the last word: a level that rose is never "losing". Pure Kotlin, unit tested.
 */
class PowerSaver {
    var saving = false
        private set

    private val samples = ArrayDeque<BatteryReading>()

    /** The lowest level seen since saving started (or the source changed); hysteresis counts from it. */
    private var lowest = 0
    private var largest = 0L
    private var inverted = false

    /** Takes a new reading and returns [saving]. */
    fun add(reading: BatteryReading): Boolean {
        learn(reading)
        val previous = samples.lastOrNull()
        if (previous != null && (previous.plugged != reading.plugged || reading.timeMs - previous.timeMs > GAP_MS)) {
            samples.clear()
            lowest = reading.percent
        }
        samples.addLast(reading)
        while (reading.timeMs - samples.first().timeMs > HISTORY_MS) samples.removeFirst()
        saving = when {
            reading.plugged == 0 -> onBattery(reading.percent)
            reading.full || reading.percent >= 100 -> false
            saving -> !recovered(reading)
            else -> losing(reading).also { if (it) lowest = reading.percent }
        }
        return saving
    }

    private fun onBattery(percent: Int) = when {
        percent <= LOW_PERCENT -> true
        percent >= LOW_PERCENT + RECOVERY_PERCENT_ON_BATTERY -> false
        else -> saving
    }

    private fun losing(now: BatteryReading): Boolean {
        val recent = samples.filter { now.timeMs - it.timeMs <= TREND_MS }
        if (now.timeMs - samples.first().timeMs < TREND_MS) return false // too soon to tell
        val current = average(recent)
        val draining = current != null && current < -LOSS_MA && now.percent <= recent.first().percent
        val dropped = now.percent < samples.first().percent && (current == null || current < LOSS_MA)
        return draining || dropped
    }

    private fun recovered(now: BatteryReading): Boolean {
        lowest = minOf(lowest, now.percent)
        if (now.percent >= lowest + GAIN_PERCENT) return true.also { samples.clear() }
        // A much stronger source shows long before the level moves.
        val current = average(samples.filter { now.timeMs - it.timeMs <= STRONG_MS })
        val long = now.timeMs - samples.first().timeMs >= STRONG_MS
        return (long && current != null && current > STRONG_MA).also { if (it) samples.clear() }
    }

    /** Microamperes or milliamperes, and which sign means charging. */
    private fun learn(reading: BatteryReading) {
        val raw = reading.currentRaw ?: return
        largest = maxOf(largest, Math.abs(raw.toLong()))
        // Unplugged it can only be discharging: a device that calls that positive counts the other way round.
        if (reading.plugged == 0 && raw != 0) inverted = raw > 0
    }

    /** Mean current in mA, negative when discharging; null when the device does not report it. */
    private fun average(list: List<BatteryReading>): Double? {
        val values = list.mapNotNull { it.currentRaw }.filter { it != 0 }
        if (values.isEmpty()) return null
        val scale = if (largest > LARGEST_MA) 1000.0 else 1.0
        return values.average() / scale * (if (inverted) -1 else 1)
    }

    companion object {
        const val SAMPLE_MS = 30_000L
        const val LOW_PERCENT = 30
        private const val RECOVERY_PERCENT_ON_BATTERY = 5
        private const val GAIN_PERCENT = 2
        const val TREND_MS = 5 * 60_000L
        private const val STRONG_MS = 2 * 60_000L
        private const val HISTORY_MS = 20 * 60_000L

        /** Longer without a reading (the panel was not in front) and the history says nothing. */
        private const val GAP_MS = 5 * 60_000L
        private const val LOSS_MA = 60.0
        private const val STRONG_MA = 400.0

        /** No tablet moves 20 A, so a larger figure means the device reports microamperes. */
        private const val LARGEST_MA = 20_000L
    }
}
