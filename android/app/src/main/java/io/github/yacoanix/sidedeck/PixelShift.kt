package io.github.yacoanix.sidedeck

import kotlin.math.roundToInt

/** Burn-in protection for static screens: a slow walk that moves one physical pixel at a time. */
object PixelShift {
    /** Time of a whole cycle, about 8.5 minutes. */
    const val CYCLE_MS = 512_000L

    /** Amplitude in physical pixels: 3 dp, and never under 4 pixels. */
    fun radius(density: Float): Int = maxOf(4, (3 * density).roundToInt())

    /**
     * Closed path around the square of side `2 * radius`: consecutive positions, including the last and the
     * first, differ by one pixel on one axis only.
     */
    fun path(radius: Int): List<Pair<Int, Int>> =
        (-radius until radius).map { it to -radius } +
            (-radius until radius).map { radius to it } +
            (radius downTo -radius + 1).map { it to radius } +
            (radius downTo -radius + 1).map { -radius to it }
}
