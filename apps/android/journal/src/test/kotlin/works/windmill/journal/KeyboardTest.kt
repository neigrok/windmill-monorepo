package works.windmill.journal

import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

// How the keyboard of a turned phone comes and goes is what emulators of Android 11 and 14 showed.
class KeyboardTest {
    private val rising = Keyboard(isUp = true, isGliding = true, isInFront = true)
    private val up = Keyboard(isUp = true, isGliding = false, isInFront = true)
    private val falling = Keyboard(isUp = false, isGliding = true, isInFront = true)
    private val down = Keyboard(isUp = false, isGliding = false, isInFront = true)
    private val upBehind = Keyboard(isUp = true, isGliding = false, isInFront = false)
    private val fallingBehind = Keyboard(isUp = false, isGliding = true, isInFront = false)
    private val downBehind = Keyboard(isUp = false, isGliding = false, isInFront = false)

    private fun timesLowered(vararg seen: Keyboard): Int {
        var lowered = 0
        runTest { Keyboard.watch(flowOf(*seen)) { lowered += 1 } }
        return lowered
    }

    @Test
    fun `a keyboard that glides away from under the page was lowered by a person`() {
        assertEquals(1, timesLowered(down, rising, up, falling, down))
    }

    @Test
    fun `while a phone is turned Android takes it at one stroke and gives it back, and nobody lowered it`() {
        val android11 = timesLowered(downBehind, down, rising, up, down, rising, up)
        val android14 = timesLowered(upBehind, up, down, rising, up)

        assertEquals(listOf(0, 0), listOf(android11, android14))
    }

    @Test
    fun `one that is taken before it has risen was not lowered`() {
        assertEquals(0, timesLowered(downBehind, down, rising, falling, down, rising, up))
    }

    @Test
    fun `a person who goes to another app and comes back has not lowered it`() {
        val takenBehind = timesLowered(up, upBehind, fallingBehind, falling, down, rising, up)
        val takenAsTheyComeBack = timesLowered(up, upBehind, falling, down, rising, up)

        assertEquals(listOf(0, 0), listOf(takenBehind, takenAsTheyComeBack))
    }

    @Test
    fun `after another app, or a new height of the keyboard, it can be lowered as before`() {
        val afterAnotherApp = timesLowered(up, downBehind, down, rising, up, falling, down)
        val asItGrows = timesLowered(up, rising, falling, down)

        assertEquals(listOf(1, 1), listOf(afterAnotherApp, asItGrows))
    }
}
