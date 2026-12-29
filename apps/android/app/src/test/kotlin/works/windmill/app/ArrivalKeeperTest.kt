package works.windmill.app

import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.core.AppEvent
import works.windmill.core.Arrival
import works.windmill.core.ArrivalStep
import works.windmill.core.Arriving
import works.windmill.core.LaneName
import works.windmill.core.RestoreStage

// How often it looks, and what it makes of a store that says no more, on a clock of the test's own.
@OptIn(ExperimentalCoroutinesApi::class)
class ArrivalKeeperTest {
    private class Played(private val clock: TestScope, vararg steps: ArrivalStep?) {
        private val left = ArrayDeque(steps.toList())
        val lookedAt = mutableListOf<Long>()
        val told = mutableListOf<AppEvent>()

        // The last step stands for good.
        val keeper = ArrivalKeeper(
            {
                lookedAt += clock.currentTime
                val step = if (left.size > 1) left.removeFirst() else left.first()
                step?.let { Arrival(listOf(Arriving(LaneName.JOURNAL, landed = 0u, total = 1u, isWhole = false)), it) }
            },
            told::add,
            clock.backgroundScope,
        )
    }

    @Test
    fun `it looks twice a second until the room opens, then every five seconds, and not while the app is behind`() = runTest {
        val played = Played(this, ArrivalStep.Waits(LaneName.JOURNAL), ArrivalStep.Waits(LaneName.JOURNAL), ArrivalStep.Opens(LaneName.JOURNAL))
        played.keeper.begin()
        advanceTimeBy(12.seconds)
        assertEquals(listOf(0L, 500L, 1_000L, 6_000L, 11_000L), played.lookedAt)

        played.keeper.hearFront(isInFront = false)
        advanceTimeBy(10.minutes)
        assertEquals(5, played.lookedAt.size)

        played.keeper.hearFront(isInFront = true)
        advanceTimeBy(1.seconds)
        assertEquals(listOf(612_000L), played.lookedAt.drop(5))
    }

    @Test
    fun `a store that says no more keeps nobody on the page`() = runTest {
        val played = Played(this, ArrivalStep.Waits(LaneName.JOURNAL), null)
        played.keeper.begin()
        advanceTimeBy(400)
        assertEquals(listOf(LaneName.JOURNAL, null), listOf(played.keeper.arrival?.step?.room, played.keeper.opening))

        advanceTimeBy(200)
        assertEquals(LaneName.JOURNAL, played.keeper.opening)
        assertEquals(listOf<AppEvent>(AppEvent.SignInRestore(RestoreStage.STARTED)), played.told)
    }
}
