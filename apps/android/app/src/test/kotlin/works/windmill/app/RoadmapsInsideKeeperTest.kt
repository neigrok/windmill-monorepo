package works.windmill.app

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.LeadsBack
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.OpenableRow
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedLine

// Over the library and a store of its own, as in the app.
class RoadmapsInsideKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    private suspend fun RoadmapKeeper.page(roadmap: String, step: String): StepPage = checkNotNull(open(roadmap).page(step))

    private suspend fun RoadmapKeeper.openable(roadmap: String): List<OpenableRow> =
        checkNotNull(open(roadmap).openable()).rows("", emptySet())

    // The step as each of the surfaces shows it: the Board, the Graph and its own page.
    private suspend fun RoadmapKeeper.shown(roadmap: String, step: String): List<PlacedStep> {
        val board = board(roadmap)
        val groups = listOf(StepState.UpNext to board.upNext, StepState.Locked to board.locked, StepState.Done to board.done)
        val onBoard = groups.firstNotNullOf { (state, steps) ->
            steps.window(0, 50).find { it.id == step }?.let { PlacedStep(it, state) }
        }

        val graph = checkNotNull(open(roadmap).graph(earlier = null))
        val place = checkNotNull(graph.place(step))
        return listOf(onBoard, PlacedStep(graph.steps(listOf(place)).single(), graph.state(place)), page(roadmap, step).step)
    }

    @Test
    fun `one act in a roadmap shows at once wherever another one opens it`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val small = keeper.plant("Small roadmap", "")
        val big = keeper.plant("", "# Big roadmap\n\n- Big task\n  - Last task\n")
        val step = keeper.idOf(big, "Big task")
        keeper.mark(big, keeper.idOf(big, "Big roadmap"), isDone = true)
        assertEquals(done, keeper.change(big, step, StepChange.OpenRoadmap(small)))

        val before = keeper.shown(big, step).map { it.state to it.row.opens }
        assertEquals(List(3) { StepState.UpNext to OpenedRoadmap(small, "Small roadmap", Counts(0, 1)) }, before)
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.mark(big, step, isDone = true))
        assertEquals(listOf("Last task"), keeper.board(big).locked.titles)

        keeper.mark(small, keeper.idOf(small, "Small roadmap"), isDone = true)
        val after = keeper.shown(big, step).map { it.state to it.row.opens }
        assertEquals(List(3) { StepState.Done to OpenedRoadmap(small, "Small roadmap", Counts(1, 1)) }, after)
        assertEquals(listOf("Last task"), keeper.board(big).upNext.titles)
        assertEquals(Counts(2, 3), keeper.open(big).counts)

        keeper.refreshList()
        assertEquals(mapOf(big to Counts(2, 3), small to Counts(1, 1)), keeper.roadmaps.listed.associate { it.id to it.counts })
    }

    @Test
    fun `a roadmap is attached and detached, a step's own mark rests meanwhile, and none is opened that leads back`() = runBlocking {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val before = keeper(shelf(backedUp, leftOut))
        val small = before.plant("Small roadmap", "")
        val big = before.plant("", "# Big roadmap\n\n- Big task\n")
        val step = before.idOf(big, "Big roadmap")
        val inner = before.idOf(small, "Small roadmap")
        before.mark(big, step, isDone = true)
        assertNull(before.page(big, step).setAside)
        assertEquals(done, before.change(big, step, StepChange.OpenRoadmap(small)))

        val keeper = keeper(shelf(backedUp, leftOut))
        assertEquals(listOf(StepState.UpNext, 1), keeper.page(big, step).run { listOf(this.step.state, setAside) })
        assertEquals(
            mapOf(small to LeadsBack.This, big to LeadsBack.Opens),
            keeper.openable(small).associate { it.id to it.leadsBack },
        )
        assertEquals(refused(Refusal.OpensThisRoadmap), keeper.change(small, inner, StepChange.OpenRoadmap(big)))
        assertEquals(refused(Refusal.IsThisRoadmap), keeper.change(small, inner, StepChange.OpenRoadmap(small)))

        assertEquals(done, keeper.change(big, step, StepChange.OpenRoadmap(null)))
        assertEquals(listOf(StepState.Done, null, null), keeper.page(big, step).run { listOf(this.step.state, this.step.row.opens, setAside) })
        assertEquals(listOf(null), keeper.openable(small).filter { it.id != small }.map { it.leadsBack })
        assertEquals(done, keeper.change(small, inner, StepChange.OpenRoadmap(big)))
    }

    @Test
    fun `a step whose roadmap was deleted says so, and may open another`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val gone = keeper.plant("Small roadmap", "")
        val other = keeper.plant("Second roadmap", "")
        val big = keeper.plant("Big roadmap", "")
        val step = keeper.idOf(big, "Big roadmap")
        keeper.change(big, step, StepChange.OpenRoadmap(gone))
        keeper.delete((keeper.deletionOfRoadmap(gone) as Ended.Made).value)

        assertEquals(List(3) { OpenedState.Missing }, keeper.shown(big, step).map { it.row.opens?.state })
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.change(big, step, StepChange.OpenRoadmap(gone)))
        assertEquals(done, keeper.change(big, step, StepChange.OpenRoadmap(other)))
        assertEquals("Second roadmap", keeper.page(big, step).step.row.opens?.title)
    }

    @Test
    fun `an attachment whose end is not known is told by what stands afterwards`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val small = keeper.plant("Small roadmap", "")
        val big = keeper.plant("Big roadmap", "")
        val step = keeper.idOf(big, "Big roadmap")
        shelf.isKnown = false

        assertEquals(done, keeper.change(big, step, StepChange.OpenRoadmap(small)))
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.change(big, step, StepChange.OpenRoadmap(null)))
    }

    @Test
    fun `lines that wait for their turn are there when the app is opened again`() = runBlocking {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val before = keeper(shelf(backedUp, leftOut))
        val id = before.plant("Original roadmap", "")
        val step = before.idOf(id, "Original roadmap")
        val line = { text: String, target: LineTarget -> TypedLine(target, Typed(text, "")) }
        val words = StepWords(
            line = line("Buy paint", LineTarget.NewSubtask),
            waiting = listOf(line("Buy nails", LineTarget.NewSubtask), line("https://example.com/wood", LineTarget.NewLink)),
        )
        before.keep(before.open(id), step, words)

        val keeper = keeper(shelf(backedUp, leftOut))
        assertEquals(words, keeper.page(id, step).unsaved)
        keeper.save(id, step, StepWords(line = words.line), left = StepWords(waiting = words.waiting))
        assertEquals(StepWords(waiting = words.waiting), keeper.page(id, step).unsaved)
    }
}
