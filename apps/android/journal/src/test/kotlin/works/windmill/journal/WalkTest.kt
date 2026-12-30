package works.windmill.journal

import androidx.compose.runtime.saveable.SaverScope
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.v2.runComposeUiTest
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class WalkTest {
    private val tonight = LocalDate.of(2026, 10, 4)
    private val yesterday = LocalDate.of(2026, 10, 3)
    private val march = LocalDate.of(2026, 3, 14)
    private val echo = Echo(march, "Big echo", 0..7, EchoOrigin.Typed, isUseful = false)

    // As Android keeps it: where nothing was saved, the page begins with a walk of its own.
    private fun kept(walk: Walk): Walk {
        val saved = with(Walk.Saver) { SaverScope { true }.save(walk) } ?: return Walk()

        return checkNotNull(Walk.Saver.restore(saved))
    }

    @Test
    fun `a walk goes on after Android has ended the app, and one that is over does not`() {
        val walk = Walk()
        walk.follow(echo, from = yesterday, tonight)

        val goesOn = kept(walk)
        assertEquals(true to listOf(yesterday, march), goesOn.isOn to goesOn.stops)
        assertEquals(yesterday, goesOn.from)

        walk.end()
        assertEquals(false, kept(walk).isOn)
    }

    @Test
    fun `a page that is deleted leaves the way, and the last one ends it`() {
        val walk = Walk()
        walk.follow(echo, from = yesterday, tonight)

        walk.keepTo { it == yesterday }
        assertEquals(true to listOf(yesterday), walk.isOn to walk.stops)

        walk.keepTo { false }
        assertEquals(false, walk.isOn)
    }

    @Test
    fun `nothing is lit for a person who went elsewhere while the list was on its way`() {
        val walk = Walk()
        walk.follow(echo, from = yesterday, tonight)
        walk.goBackTo(yesterday)

        walk.arrive(march, echo)
        assertEquals(null to null, walk.arrivedAt to walk.lit)
    }

    @Test
    fun `how long before is told to the nearest month, in weeks below that and in years above`() = runComposeUiTest {
        val told = mutableListOf<String>()
        setContent {
            told += LocalDate.of(2026, 7, 19).before(LocalDate.of(2026, 7, 20))
            told += LocalDate.of(2026, 7, 5).before(LocalDate.of(2026, 7, 20))
            told += LocalDate.of(2026, 7, 5).before(LocalDate.of(2026, 7, 21))
            told += march.before(LocalDate.of(2026, 8, 4))
            told += march.before(LocalDate.of(2027, 3, 1))
            told += march.before(LocalDate.of(2028, 9, 1))
        }
        waitForIdle()

        assertEquals(listOf("1 WK", "2 WK", "1 MO", "5 MO", "1 YR", "2 YR"), told)
    }

    @Test
    fun `where the phone has less motion, the lit words stand and go without a change on the way`() {
        val still = object : MotionDurationScale {
            override val scaleFactor = 0f
        }
        var isDim = false

        runComposeUiTest(effectContext = still) {
            mainClock.autoAdvance = false
            setContent { PageWords("Big task", lit = 0..2, onDim = { isDim = true }) }

            mainClock.advanceTimeBy(2_500)
            assertEquals(false, isDim)

            mainClock.advanceTimeBy(200)
            assertEquals(true, isDim)
        }
    }
}
