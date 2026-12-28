package works.windmill.app

import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.AskedRoadmap
import works.windmill.core.DeviceStart
import works.windmill.core.OpenedRoadmap as StoredOpening
import works.windmill.core.OpenedRoadmapState
import works.windmill.core.RoadmapCounts
import works.windmill.core.RoadmapHue
import works.windmill.core.RoadmapPart
import works.windmill.core.RoadmapRefusal
import works.windmill.core.TextFault
import works.windmill.core.TypedStep
import works.windmill.roadmap.kept.Board
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Excerpt
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Landing
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.Steps
import works.windmill.roadmap.kept.Unlocks

// Over the library and a store of its own, as in the app.
class RoadmapKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    // A store that opens or not, and ends a write as it is told, whether it wrote or not.
    private class Unsteady(private val shelf: RoadmapShelf) : RoadmapShelf by shelf {
        var opens = true
        var writes = true
        var isKnown = true
        var lists = 0
        var reads = 0

        override suspend fun list(): ListMoment? {
            lists++
            return if (opens) shelf.list()?.let(::List) else null
        }

        override suspend fun open(roadmap: String): Asked {
            reads++

            return when (val asked = if (opens) shelf.open(roadmap) else Asked.Unread) {
                is Asked.Read -> Asked.Read(Moment(asked.moment))
                Asked.Unread, Asked.Gone -> asked
            }
        }

        private inner class List(private val list: ListMoment) : ListMoment by list {
            override suspend fun create(roadmap: NewRoadmap) = ended { list.create(roadmap) }

            override suspend fun delete(roadmap: String) = ended { list.delete(roadmap) }
        }

        private inner class Moment(private val moment: RoadmapMoment) : RoadmapMoment by moment {
            override suspend fun stepsSince(earlier: RoadmapMoment) = moment.stepsSince((earlier as Moment).moment)

            override suspend fun mark(step: String, isDone: Boolean) = ended { moment.mark(step, isDone) }

            override suspend fun create(step: NewStep) = ended { moment.create(step) }

            override suspend fun recolour(steps: Set<String>, hue: Hue) = ended { moment.recolour(steps, hue) }

            override suspend fun delete(steps: Set<String>) = ended { moment.delete(steps) }

            override suspend fun rename(title: String) = ended { moment.rename(title) }

            override suspend fun add(plan: Plan) = ended { moment.add(plan) }
        }

        private suspend fun <T> ended(write: suspend () -> RoadmapEnd<T>): RoadmapEnd<T> {
            val actual = if (writes) write() else RoadmapEnd.NotWritten
            return if (isKnown) actual else RoadmapEnd.NotKnown
        }
    }

    private fun device(backedUp: File, leftOut: File) =
        PhoneDevice({ DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", "/usr/share/zoneinfo") }) {
            throw AssertionError("${it.call} failed")
        }

    private fun shelf(backedUp: File, leftOut: File) = Unsteady(StoredRoadmap(device(backedUp, leftOut)))

    private fun shelf() = shelf(phone.newFolder("backed_up"), phone.newFolder("left_out"))

    private suspend fun CoroutineScope.look(keeper: RoadmapKeeper) {
        keeper.look()
        coroutineContext.job.children.forEach { it.join() }
    }

    private suspend fun CoroutineScope.keeper(shelf: RoadmapShelf) = RoadmapKeeper(shelf, this).also { look(it) }

    private val RoadmapKeeper.roadmaps: Roadmaps get() = checkNotNull(roadmap).roadmaps

    private suspend fun RoadmapKeeper.open(id: String): OpenRoadmap = (roadmaps.open(id) as Opening.Read).roadmap

    private suspend fun RoadmapKeeper.board(id: String): Board = open(id).board(BoardQuery())

    private suspend fun RoadmapKeeper.plant(title: String, text: String): String {
        val id = checkNotNull(newRoadmapId())
        assertEquals(done, create(NewRoadmap(id, title, readPlan(text, into = null))))
        return id
    }

    private suspend fun RoadmapKeeper.idOf(roadmap: String, title: String): String {
        val board = board(roadmap)
        return listOf(board.upNext, board.locked, board.done).flatMap { it.window(0, 50) }.single { it.title == title }.id
    }

    private val Steps.titles get() = window(0, 50).map { it.title }

    private val done = Ended.Made(Unit)

    private fun refused(why: Refusal) = Ended.Refused(why)

    @Test
    fun `a roadmap that was made and worked on is there when the app is opened again`() = runBlocking {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val keeper = keeper(shelf(backedUp, leftOut))
        assertNull(keeper.roadmaps.first)

        val first = keeper.plant("Original roadmap", "")
        val second = keeper.plant("Second roadmap", "")
        assertEquals(second, keeper.roadmaps.first)

        val start = keeper.idOf(first, "Original roadmap")
        val step = checkNotNull(keeper.newStepId(first))
        val landing = Landing(StepState.Locked, Hue.Sky, waitsFor = 1, needs = "Original roadmap")
        assertEquals(landing, keeper.open(first).landing(after = start))
        assertEquals(done, keeper.create(NewStep(step, first, "Big task", "Read the BIG book", after = start)))
        val opened = keeper.board(first)
        assertEquals(Unlocks("Big task", more = 0), opened.upNext.window(0, 1).single().unlocks)
        assertEquals(listOf(1, false), opened.locked.window(0, 1).single().run { listOf(toGo, !canBeDeleted) })
        assertFalse(opened.upNext.window(0, 1).single().canBeDeleted)
        assertEquals(Ended.Made(setOf(step)), keeper.mark(first, start, isDone = true))
        keeper.remember(second)

        val again = keeper(shelf(backedUp, leftOut))
        assertEquals(second, again.roadmaps.first)
        val listed = setOf(Listing(first, "Original roadmap", Counts(1, 2)), Listing(second, "Second roadmap", Counts(0, 1)))
        assertEquals(listed, again.roadmaps.listed.toSet())
        assertEquals(listOf(second), again.roadmaps.find("SECOND").map { it.id })

        val open = again.open(first)
        assertEquals(listOf(first, "Original roadmap", Counts(1, 2), true), listOf(open.id, open.title, open.counts, open.takesSteps))
        assertEquals(Hue.entries.toSet(), open.kinds.map { it.hue }.toSet())
        val board = open.board(BoardQuery(words = "book", revealed = start))
        assertTrue(board.hidesRevealed)
        assertEquals(Excerpt("Read the BIG book", 13 until 17), board.upNext.window(0, 50).single().found)
        assertEquals(listOf(0, null), listOf(board.upNext.place(step), board.done.place(step)))
        assertEquals(listOf("Original roadmap"), again.board(first).done.titles)

        assertEquals(Ended.Made(emptySet<String>()), again.mark(first, start, isDone = false))
        assertEquals(listOf("Big task"), again.board(first).locked.titles)
        assertEquals(done, again.rename(first, " Renamed "))
        assertEquals(setOf("Renamed", "Second roadmap"), again.roadmaps.listed.map { it.title }.toSet())
    }

    @Test
    fun `several steps are recoloured and deleted as they were chosen on the board`() = runBlocking {
        val keeper = keeper(shelf())
        val id = keeper.plant("", "# Original roadmap\n\n- Big task\n- Small task\n- Last task\n")
        val last = keeper.idOf(id, "Last task")

        val ofAll = keeper.board(id).chosen(Choice(isAllBut = true))
        assertEquals(listOf(4, true), listOf(ofAll.count, ofAll.isEverything))
        assertEquals(refused(Refusal.KeepsOneStart), keeper.deletionOfSteps(id, ofAll))

        assertEquals(done, keeper.recolour(id, keeper.board(id).chosen(Choice(setOf(last))), Hue.Plum))
        val one = keeper.board(id).chosen(Choice(setOf(last)))
        assertEquals(listOf(1, false, Hue.Plum, 1), listOf(one.count, one.isEverything, one.kind?.hue, one.kinds))
        val deletion = (keeper.deletionOfSteps(id, one) as Ended.Made).value as Deletion.OfStep
        assertEquals(listOf(last, "Last task", null, false), deletion.run { listOf(step, title, openers, losesWords) })

        val start = keeper.idOf(id, "Original roadmap")
        val both = keeper.board(id).chosen(Choice(setOf(start, last), isAllBut = true))
        val ofBoth = Deletion.OfSteps(id, both, roadmaps = 0, owned = null, losesWords = false)
        assertEquals(Ended.Made(ofBoth), keeper.deletionOfSteps(id, both))
        assertEquals(done, keeper.delete(ofBoth))
        assertEquals(done, keeper.delete(ofBoth))
        assertEquals(done, keeper.delete(deletion))
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.deletionOfStep(id, last))
        assertEquals(listOf(1, 0), keeper.board(id).run { listOf(upNext.count, locked.count) })

        val ofRoadmap = Deletion.OfRoadmap(id, "Original roadmap", openers = null, losesWords = false)
        assertEquals(Ended.Made(ofRoadmap), keeper.deletionOfRoadmap(id))
        assertEquals(done, keeper.delete(ofRoadmap))
        assertEquals(listOf(emptyList<Listing>(), null), keeper.roadmaps.run { listOf(listed, first) })
        assertEquals(Opening.Gone, keeper.roadmaps.open(id))
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.deletionOfRoadmap(id))
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.mark(id, start, isDone = true))
    }

    @Test
    fun `what is made twice under one id is made once and answered alike`() = runBlocking {
        val keeper = keeper(shelf())
        val roadmap = NewRoadmap(checkNotNull(keeper.newRoadmapId()), "Original roadmap", plan = null)
        val answers = listOf(keeper.create(roadmap), keeper.create(roadmap))
        assertEquals(listOf(done, done), answers)
        assertEquals(listOf(Listing(roadmap.id, "Original roadmap", Counts(0, 1))), keeper.roadmaps.listed)

        val step = NewStep(checkNotNull(keeper.newStepId(roadmap.id)), roadmap.id, "Big task", "", after = null)
        assertEquals(listOf(done, done), listOf(keeper.create(step), keeper.create(step)))
        assertEquals(listOf("Big task", "Original roadmap"), keeper.board(roadmap.id).upNext.titles.sortedBy { it })
    }

    @Test
    fun `two steps ticked off at once unlock what waits for both`() = runBlocking {
        val device = device(phone.newFolder("backed_up"), phone.newFolder("left_out"))
        val earlier = keeper(StoredRoadmap(device))
        val id = earlier.plant("Big task", "")
        val big = earlier.idOf(id, "Big task")
        val small = checkNotNull(earlier.newStepId(id))
        earlier.create(NewStep(small, id, "Small task", "", after = null))

        // The room makes no step that waits for two.
        val last = checkNotNull(earlier.newStepId(id))
        device.Lane().ask {
            val opened = (it.openRoadmap(id).roadmap as AskedRoadmap.Open).roadmap
            it.createStep(opened, TypedStep(last, "Last task", "", RoadmapHue.SKY, follows = listOf(big, small)))
        }
        val keeper = keeper(StoredRoadmap(device))

        val ended = listOf(big, small).map { async { keeper.mark(id, it, isDone = true) } }.awaitAll()

        assertEquals(listOf(Ended.Made(emptySet()), Ended.Made(setOf(last))), ended)
        assertEquals(listOf("Big task", "Small task"), keeper.board(id).done.titles.sortedBy { it })
    }

    @Test
    fun `a plan is read back under the name typed, and copied steps are added in their order`() = runBlocking {
        val keeper = keeper(shelf())
        assertNull(keeper.readPlan(" \n", into = null))
        val plan = checkNotNull(keeper.readPlan("# Original roadmap\n\n- [x] Big task\n- Small task\n", into = null))
        assertEquals(listOf("Original roadmap", 0, 1, 0, 3), plan.run { listOf(title, branches, done, notes, steps.count) })
        val start = PlannedStep("Renamed", Hue.Terracotta, StepState.UpNext)
        assertEquals(listOf(start), plan.named("Renamed").steps.window(0, 1))

        val id = checkNotNull(keeper.newRoadmapId())
        assertEquals(done, keeper.create(NewRoadmap(id, "Renamed", plan)))
        assertEquals(listOf("Renamed"), keeper.board(id).upNext.titles)

        assertNull(keeper.readPlan(" \n", into = id))
        val copied = checkNotNull(keeper.readPlan("- New task\n- Last task\n", into = id))
        val added = (keeper.add(copied, id) as Ended.Made).value
        assertEquals(listOf("New task", "Last task").map { keeper.idOf(id, it) }, added)
    }

    @Test
    fun `a write whose end is not known is told by what stands afterwards`() = runBlocking {
        val shelf = shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Original roadmap", "")
        val start = keeper.idOf(id, "Original roadmap")
        val step = NewStep(checkNotNull(keeper.newStepId(id)), id, "Big task", "", after = start)
        val another = NewRoadmap(checkNotNull(keeper.newRoadmapId()), "Second roadmap", plan = null)
        val copied = checkNotNull(keeper.readPlan("- Small task\n", into = id))
        shelf.isKnown = false

        suspend fun answers(): List<Ended<*>> {
            val ofStart = keeper.board(id).chosen(Choice(setOf(start)))
            return listOf(
                keeper.create(step),
                keeper.mark(id, start, isDone = true),
                keeper.recolour(id, ofStart, Hue.Plum),
                keeper.rename(id, " Renamed "),
                keeper.create(another),
                keeper.delete(Deletion.OfRoadmap(another.id, "Second roadmap", openers = null, losesWords = false)),
            )
        }

        shelf.writes = false
        // What was never made is gone already.
        assertEquals(List(5) { Ended.NotWritten } + done, answers())
        assertEquals(Ended.NotWritten, keeper.add(copied, id))
        shelf.writes = true
        assertEquals(listOf(done, Ended.Made(setOf(step.id)), done, done, done, done), answers())

        val added = (keeper.add(copied, id) as Ended.Made).value
        assertEquals(listOf(keeper.idOf(id, "Small task")), added)
        val ofStep = (keeper.deletionOfStep(id, step.id) as Ended.Made).value
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.delete(ofStep))
        shelf.writes = true
        assertEquals(done, keeper.delete(ofStep))
    }

    @Test
    fun `roadmaps that could not be read are opened when a person asks again`() = runBlocking {
        val shelf = shelf()
        shelf.opens = false
        val keeper = keeper(shelf)
        assertTrue(keeper.isShut)
        assertNull(keeper.roadmap)
        assertNull(keeper.newRoadmapId())

        shelf.opens = true
        look(keeper)
        assertFalse(keeper.isShut)

        val id = keeper.plant("Original roadmap", "")
        shelf.opens = false
        assertEquals(Opening.Unread, keeper.roadmaps.open(id))
        assertEquals(Ended.NotWritten, keeper.deletionOfStep(id, "missing"))
        shelf.opens = true
        assertEquals(id, keeper.open(id).id)
    }

    @Test
    fun `a change to a roadmap's steps reads that roadmap once, and the list as it is looked at`() = runBlocking {
        val shelf = shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Original roadmap", "")
        val start = keeper.idOf(id, "Original roadmap")
        val lists = shelf.lists
        val reads = shelf.reads

        keeper.mark(id, start, isDone = true)
        look(keeper)
        assertEquals(Counts(1, 1), keeper.open(id).counts)
        assertEquals(1, keeper.board(id).done.count)
        assertEquals(reads + 1, shelf.reads)
        assertEquals(listOf(lists, Counts(0, 1)), listOf(shelf.lists, keeper.roadmaps.listed.single().counts))

        keeper.refreshList()
        keeper.refreshList()
        assertEquals(1, keeper.board(id).done.count)
        assertEquals(reads + 1, shelf.reads)
        assertEquals(listOf(lists + 1, Counts(1, 1)), listOf(shelf.lists, keeper.roadmaps.listed.single().counts))
    }

    @Test
    fun `what the library refuses is said as what is wrong with it`() = runBlocking {
        val shelf = shelf()
        val keeper = keeper(shelf)
        assertEquals(Limits(stepTitle = 200, description = 16000, roadmapTitle = 200), shelf.limits)
        val id = keeper.plant("Original roadmap", "")

        val unfit = NewStep(checkNotNull(keeper.newStepId(id)), id, "a".repeat(201), "", after = null)
        val alone = keeper.newRoadmapId().let { NewRoadmap(checkNotNull(it), " ", plan = null) }
        val refusals = listOf(
            keeper.create(unfit),
            keeper.create(alone),
            keeper.create(unfit.copy(title = "Big task", after = "missing")),
            keeper.deletionOfStep(id, keeper.idOf(id, "Original roadmap")),
        )
        val expected = listOf(Refusal.Unfit, Refusal.Unfit, Refusal.ChangedElsewhere, Refusal.KeepsOneStart)
        assertEquals(expected.map(::refused), refusals)

        val blank = TextFault.BLANK
        val said = mapOf(
            RoadmapRefusal.Full(RoadmapPart.STEPS) to Refusal.Full,
            RoadmapRefusal.Full(RoadmapPart.LINKS) to Refusal.Full,
            RoadmapRefusal.Full(RoadmapPart.KINDS) to Refusal.Full,
            RoadmapRefusal.KeepsStart to Refusal.KeepsOneStart,
            RoadmapRefusal.StepGone("big") to Refusal.ChangedElsewhere,
            RoadmapRefusal.OpensRoadmap("big") to Refusal.ChangedElsewhere,
            RoadmapRefusal.OwnedByStep to Refusal.ChangedElsewhere,
            RoadmapRefusal.HueWorn(RoadmapHue.PLUM) to Refusal.ChangedElsewhere,
            RoadmapRefusal.Loop to Refusal.Unfit,
            RoadmapRefusal.Name(blank) to Refusal.Unfit,
            RoadmapRefusal.KindText(0u, blank) to Refusal.Unfit,
            RoadmapRefusal.StepName(0u, blank) to Refusal.Unfit,
            RoadmapRefusal.StepDescription(0u, blank) to Refusal.Unfit,
            RoadmapRefusal.StepIcon(0u, blank) to Refusal.Unfit,
            RoadmapRefusal.StepLinks(0u) to Refusal.Unfit,
            RoadmapRefusal.StepTaken("big") to Refusal.Other,
            RoadmapRefusal.RoadmapTaken("big") to Refusal.Other,
        )
        assertEquals(said, said.keys.associateWith(::shownRefusal))
    }

    @Test
    fun `only a roadmap that can be gone into says how far it is`() {
        fun shown(state: OpenedRoadmapState) =
            shownOpening(StoredOpening("away", "Second roadmap", state, RoadmapCounts(1u, 2u)))
        fun expected(state: OpenedState, counts: Counts? = null) = OpenedRoadmap("away", "Second roadmap", counts, state)

        val states = mapOf(
            OpenedRoadmapState.HERE to expected(OpenedState.Readable, Counts(1, 2)),
            OpenedRoadmapState.LOOPS_BACK to expected(OpenedState.LoopsBack),
            OpenedRoadmapState.ON_ITS_WAY to expected(OpenedState.Unread),
            OpenedRoadmapState.NOT_KNOWN to expected(OpenedState.Missing),
            OpenedRoadmapState.GONE to expected(OpenedState.Missing),
        )
        assertEquals(states, OpenedRoadmapState.entries.associateWith(::shown))
    }
}
