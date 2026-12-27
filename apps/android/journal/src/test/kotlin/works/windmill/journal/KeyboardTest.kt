package works.windmill.journal

import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

// The waits are those that emulators of the three versions showed.
class KeyboardTest {
    private val up = Keyboard(isUp = true, isInFront = true)
    private val down = Keyboard(isUp = false, isInFront = true)
    private val upBehind = Keyboard(isUp = true, isInFront = false)
    private val downBehind = Keyboard(isUp = false, isInFront = false)

    private fun timesLowered(vararg seen: Pair<Keyboard, Int>): Int {
        var lowered = 0
        runTest {
            val keyboards = flow {
                for ((keyboard, milliseconds) in seen) {
                    emit(keyboard)
                    delay(milliseconds.milliseconds)
                }
            }
            Keyboard.watch(keyboards) { lowered += 1 }
        }
        return lowered
    }

    @Test
    fun `a keyboard that leaves from under the page was lowered by a person`() {
        assertEquals(1, timesLowered(down to 700, up to 5_000, down to 5_000))
    }

    @Test
    fun `while a phone is turned it may drop and rise again, and nobody lowered it`() {
        val android11 = timesLowered(downBehind to 180, down to 456, up to 78, down to 130, up to 5_000)
        val android14 = timesLowered(upBehind to 528, up to 186, down to 441, up to 5_000)

        assertEquals(listOf(0, 0), listOf(android11, android14))
    }

    @Test
    fun `a person who goes to another app and comes back has not lowered it`() {
        val android14 = timesLowered(up to 5_000, upBehind to 988, downBehind to 886, down to 473, up to 5_000)
        val android17 = timesLowered(up to 5_000, upBehind to 1_731, downBehind to 68, down to 588, up to 5_000)

        assertEquals(listOf(0, 0), listOf(android14, android17))
    }

    @Test
    fun `after another app it can be lowered as before`() {
        assertEquals(1, timesLowered(up to 5_000, downBehind to 900, down to 500, up to 5_000, down to 5_000))
    }
}
