package io.github.yacoanix.sidedeck

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Test

class PixelShiftTest {
    @Test
    fun closedPathMovesOnePixelAtATimeAndReachesEveryEdge() {
        for (r in listOf(4, 6, 9)) {
            val path = PixelShift.path(r)
            assertEquals(8 * r, path.toSet().size)
            assertEquals(8 * r, path.size)
            path.forEachIndexed { i, (x, y) ->
                val (nx, ny) = path[(i + 1) % path.size] // the last step returns to the start
                assertEquals(1, abs(nx - x) + abs(ny - y))
            }
            assertEquals(-r, path.minOf { it.first })
            assertEquals(r, path.maxOf { it.first })
            assertEquals(-r, path.minOf { it.second })
            assertEquals(r, path.maxOf { it.second })
        }
    }

    @Test
    fun amplitudeFollowsTheDensityWithAFloor() {
        assertEquals(4, PixelShift.radius(1f))
        assertEquals(4, PixelShift.radius(1.33125f))
        assertEquals(9, PixelShift.radius(3f))
    }
}
