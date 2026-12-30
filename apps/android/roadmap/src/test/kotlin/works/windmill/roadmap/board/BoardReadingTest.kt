package works.windmill.roadmap.board

import java.time.Instant
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.StepState

class BoardReadingTest {
    private val chain = List(20) { FakeStep("step $it", after = setOfNotNull("step ${it - 1}".takeIf { _ -> it > 0 })) }
    private val store = RoadmapFake(listOf(FakeRoadmap("big", "Big roadmap", chain)))
    private val reading = BoardReading()

    private suspend fun read(query: BoardQuery = BoardQuery()) = reading.read(store.moment.open("big"), query, store.moment)

    private fun seen(stands: Boolean) = reading.board(store.moment, stands)

    private fun firstUpNext(stands: Boolean) = seen(stands)?.upNext?.row(0)?.id

    @Test
    fun `a Board that stands keeps its moment, and shows the newest once it is let go`() = runTest {
        read()
        assertEquals("step 0", firstUpNext(stands = false))

        store.change("big") { it.drop(1) }
        read()
        assertEquals("step 0", firstUpNext(stands = true))
        assertEquals("step 1", firstUpNext(stands = false))
    }

    @Test
    fun `another query shows at once, whether the Board stands or not`() = runTest {
        read()
        seen(stands = false)

        read(BoardQuery(words = "step 7"))
        assertEquals(listOf(0, 1), seen(stands = true)?.run { listOf(upNext.count, locked.count) })
    }

    @Test
    fun `a moment that is already overtaken is never seen`() = runTest {
        read()
        val first = seen(stands = false)

        store.change("big") { it.drop(1) }
        read()
        store.change("big") { it.drop(1) }
        assertSame(first, seen(stands = false))

        read()
        assertEquals("step 2", firstUpNext(stands = false))
    }

    @Test
    fun `the nearest locked steps are shown, and after them the one that was just made`() = runTest {
        read(BoardQuery(revealed = "step 15"))
        val drawn = checkNotNull(seen(stands = false))
        val layout = BoardLayout(drawn, isWhole = false)

        val shown = List(layout.lockedShown) { drawn.locked.row(layout.lockedPlace(it)).title }
        assertEquals(listOf("step 1", "step 2", "step 3", "step 4", "step 5", "step 15"), shown)

        // Up next's head and row, the head of Locked, and five rows.
        assertEquals(listOf(1, 3, 8, null), listOf("step 0", "step 1", "step 15", "step 9").map(layout::place))
        assertEquals(17, BoardLayout(drawn, isWhole = true).place("step 15"))
    }

    @Test
    fun `a roadmap with nothing left to do shows what is done`() = runTest {
        store.change("big") { steps -> steps.map { it.copy(doneAt = Instant.EPOCH) } }
        read()
        val layout = BoardLayout(checkNotNull(seen(stands = false)), isWhole = false)

        assertEquals(listOf(true, true, false), listOf(layout.isAllDone, layout.showsDone, layout.leadsToDone))
        assertEquals(2, layout.place("step 0"))
    }

    @Test
    fun `the Graph after a mark has the seats of the one before it`() = runTest {
        suspend fun graph(): Graph {
            read()
            reading.map.read((reading.opening as Opening.Read).roadmap)
            return checkNotNull(reading.map.drawn?.graph)
        }

        val first = graph()
        store.change("big") { steps -> steps.map { if (it.id == "step 0") it.copy(doneAt = Instant.EPOCH) else it } }
        val marked = graph()
        assertSame(first.seats, marked.seats)
        assertEquals(listOf(StepState.UpNext, StepState.Done), listOf(first, marked).map { it.state(0) })
    }
}
