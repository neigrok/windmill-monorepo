package works.windmill.app

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.syncing.Sessions
import works.windmill.core.ActivityDayName
import works.windmill.core.AsideDeed as StoredDeed
import works.windmill.core.AsideReason as StoredReason
import works.windmill.core.AskedRoadmap
import works.windmill.core.Awaits as StoredAwaits
import works.windmill.core.Cause
import works.windmill.core.Device
import works.windmill.core.Heard
import works.windmill.core.HeldRoadmaps
import works.windmill.core.LeadsBack
import works.windmill.core.NewStep as StoredNewStep
import works.windmill.core.OpenedRoadmap as StoredOpening
import works.windmill.core.OpenedRoadmapState
import works.windmill.core.OutdatedRead
import works.windmill.core.Report
import works.windmill.core.RoadmapCounts
import works.windmill.core.RoadmapHue
import works.windmill.core.RoadmapPart
import works.windmill.core.RoadmapRefusal
import works.windmill.core.StepPagePart
import works.windmill.core.TextFault
import works.windmill.core.TypedStep
import works.windmill.roadmap.kept.AsideChange
import works.windmill.roadmap.kept.AsideDeed
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.AsideReason
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Excerpt
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.GuideAbove
import works.windmill.roadmap.kept.HalfMadeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.Landing
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.ListedFolder
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.Meeting
import works.windmill.roadmap.kept.NewLink
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.Unlocks
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceRequest

// Over the library and a store of its own, as in the app.
class RoadmapKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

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
        val step = keeper.newStepId(first)
        val landing = Landing(StepState.Locked, waitsFor = 1, needs = "Original roadmap")
        assertEquals(landing, keeper.open(first).landing(listOf(start)))
        assertEquals(done, keeper.create(NewStep(step, first, "Big task", "Read the BIG book", requires = listOf(start))))
        val opened = keeper.board(first)
        assertEquals(Unlocks("Big task", more = 0), opened.upNext.window(0, 1).single().unlocks)
        assertEquals(listOf(1, false), opened.locked.window(0, 1).single().run { listOf(toGo, !canBeDeleted) })
        assertFalse(opened.upNext.window(0, 1).single().canBeDeleted)
        assertEquals(Ended.Made(setOf(step)), keeper.mark(first, start, isDone = true))
        keeper.remember(second)
        keeper.views.leave(first, isGraph = true)
        keeper.views.leave(second, isGraph = true)
        keeper.views.leave(second, isGraph = false)
        untilAtRest()

        val again = keeper(shelf(backedUp, leftOut))
        assertEquals(second, again.roadmaps.first)
        assertEquals(listOf(true, false), listOf(first, second).map(again.views::isGraph))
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
        assertEquals(done, again.change(first, RoadmapChange.Rename(" Renamed ")))
        again.refreshList()
        assertEquals(setOf("Renamed", "Second roadmap"), again.roadmaps.listed.map { it.title }.toSet())
    }

    @Test
    fun `what came to the store from elsewhere is shown in the list and on the Board once it is read again`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val first = keeper.plant("Original roadmap", "")
        assertEquals(listOf("Original roadmap"), keeper.board(first).upNext.titles)

        val elsewhere = keeper(shelf)
        val step = elsewhere.newStepId(first)
        assertEquals(done, elsewhere.create(NewStep(step, first, "Big task")))
        elsewhere.plant("Second roadmap", "")
        keeper.readAgain()
        keeper.refreshList()

        assertEquals(setOf("Original roadmap", "Second roadmap"), keeper.roadmaps.listed.map { it.title }.toSet())
        assertEquals(setOf("Original roadmap", "Big task"), keeper.board(first).upNext.titles.toSet())
    }

    // It was typed on its page while the step was deleted elsewhere.
    @Test
    fun `what was typed on a step that is not there is set aside at once, and discarded as it was shown`() = runBlocking {
        val shelf = phone.shelf()
        val earlier = keeper(shelf)
        val roadmap = earlier.plant("Original roadmap", "")
        val opened = earlier.open(roadmap)
        val (step, other) = List(2) { earlier.newStepId(roadmap) }
        val lists = shelf.lists
        assertEquals(done, earlier.keep(opened, step, StepWords(note = Typed("Two", ""))))
        assertEquals(lists, shelf.lists)

        // The roadmap that they were typed in is none that this one has read, as one that is gone.
        val keeper = keeper(shelf)
        assertEquals(done, keeper.keep(opened, step, StepWords(note = Typed("Two at a time.", ""))))
        val typed = StepWords(name = Typed("New task", ""), description = Typed("All about it.", ""))
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.keep(opened, other, typed))
        shelf.writes = true
        assertEquals(done, keeper.keep(opened, other, typed))

        val shown = keeper.roadmaps
        val changes = shown.setAside.single().changes.sortedBy { it.title }
        val (first, second) = changes.map { it.id }
        val expected = listOf(
            AsideChange(first, "New task", AsideDeed.StepEdited, "New task\n\nAll about it."),
            AsideChange(second, "Two at a time.", AsideDeed.StepEdited, "Two at a time."),
        )
        val group = AsideGroup("Original roadmap", AsideReason.StepDeleted, expected)
        assertEquals(listOf(group), shown.setAside.map { it.copy(changes = changes) })

        shelf.isKnown = false
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.discard(shown, setOf(first, second)))
        shelf.writes = true
        assertEquals(done, keeper.discard(shown, setOf(first, second)))
        assertEquals(emptyList<AsideGroup>(), keeper.roadmaps.setAside)
    }

    @Test
    fun `a step that was left half made is begun again as its form stood, until it is let go`() = runBlocking {
        val shelf = phone.shelf()
        val earlier = keeper(shelf)
        val (roadmap, other) = listOf("Original roadmap", "Second roadmap").map { earlier.plant(it, "- Big task") }
        val opened = earlier.open(roadmap)
        val start = earlier.idOf(roadmap, "Original roadmap")
        val step = checkNotNull(earlier.beginStep(roadmap, "New task", after = null)).step.copy(
            description = "All about it.",
            hue = Hue.Plum,
            opens = listOf(earlier.idOf(roadmap, "Big task")),
            opened = other,
            links = listOf(NewLink("https://example.com/one", "First page")),
        )
        val left = HalfMadeStep(step, "example.com/two")
        assertEquals("New task", step.title)
        shelf.writes = false
        assertEquals(Ended.NotWritten, earlier.keep(opened, left))
        shelf.writes = true
        assertEquals(done, earlier.keep(opened, left))

        val keeper = keeper(shelf)
        val begun = left.copy(step = step.copy(requires = listOf(start)))
        assertEquals(begun, keeper.beginStep(roadmap, "Another task", after = start))
        assertEquals(emptyList<AsideGroup>(), keeper.roadmaps.setAside)

        assertEquals(done, keeper.keep(opened, step.id, StepWords()))
        assertNotEquals(step.id, keeper.newStepId(roadmap))
    }

    @Test
    fun `a list that was read before a roadmap was made is not shown after it`() = runBlocking {
        val shelf = phone.shelf()
        val isRead = CompletableDeferred<Unit>()
        val goesOn = CompletableDeferred<Unit>()
        var waits = false
        val slow = object : RoadmapShelf by shelf {
            override suspend fun list(): ListMoment? {
                val isSlow = waits
                waits = false
                val list = shelf.list()
                if (isSlow) {
                    isRead.complete(Unit)
                    goesOn.await()
                }
                return list
            }
        }
        val keeper = keeper(slow)

        keeper(shelf).plant("Second roadmap", "")
        keeper.readAgain()
        waits = true
        val again = launch { keeper.refreshList() }
        isRead.await()
        val planted = async { keeper.plant("Original roadmap", "") }
        // One that does not wait for the reading has ended by then.
        withTimeoutOrNull(1_000) { planted.join() }
        goesOn.complete(Unit)

        planted.await()
        again.join()
        keeper.refreshList()
        assertEquals(setOf("Original roadmap", "Second roadmap"), keeper.roadmaps.listed.map { it.title }.toSet())
    }

    // A mark that is sent, taken and brought back is told of each time, and mostly nothing that was read has changed.
    @Test
    fun `a change reads anew only what it has made old`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val first = keeper.plant("Original roadmap", "")
        val second = keeper.plant("Second roadmap", "")
        listOf(first, second).forEach { keeper.open(it) }
        val lists = shelf.lists
        val reads = shelf.reads

        val elsewhere = keeper(shelf.shelf)
        assertEquals(done, elsewhere.create(NewStep(elsewhere.newStepId(second), second, "Big task")))
        keeper.readAgain()
        assertEquals(listOf(1, 2), listOf(first, second).map { keeper.open(it).counts.total })
        assertEquals(listOf(lists, reads + 1), listOf(shelf.lists, shelf.reads))

        val shown = keeper.roadmaps
        repeat(3) { keeper.readAgain() }
        assertSame(shown, keeper.roadmaps)

        keeper.refreshList()
        assertEquals(setOf(Counts(0, 1), Counts(0, 2)), keeper.roadmaps.listed.map { it.counts }.toSet())
        listOf(first, second).forEach { keeper.open(it) }
        assertEquals(listOf(lists + 1, reads + 1), listOf(shelf.lists, shelf.reads))
    }

    @Test
    fun `a list whose rest is still to come is read again after every change`() = runBlocking {
        val shelf = phone.shelf()
        shelf.awaits = Awaits.Network
        val keeper = keeper(shelf)
        assertEquals(Awaits.Network, keeper.roadmaps.awaits)

        shelf.awaits = null
        keeper.readAgain()
        keeper.refreshList()
        assertNull(keeper.roadmaps.awaits)
    }

    @Test
    fun `two pages that ask for the list at once have it read once`() = runBlocking {
        val shelf = phone.shelf()
        val goesOn = CompletableDeferred<Unit>()
        var lists = 0
        var waits = false
        val slow = object : RoadmapShelf by shelf {
            override suspend fun list(): ListMoment? {
                lists++
                if (waits) goesOn.await()
                return shelf.list()
            }
        }
        val keeper = keeper(slow)
        keeper(shelf).plant("Original roadmap", "")
        keeper.readAgain()

        // Each goes as far as it comes before the next line is reached.
        lists = 0
        waits = true
        val pages = List(2) { launch(start = CoroutineStart.UNDISPATCHED) { keeper.refreshList() } }
        goesOn.complete(Unit)
        pages.joinAll()
        assertEquals(1, lists)
        assertEquals(listOf("Original roadmap"), keeper.roadmaps.listed.map { it.title })
    }

    // The first change is still asked about while the second comes, and its answer is of before the second.
    @Test
    fun `a change that comes while another is asked about is not lost`() = runBlocking {
        val shelf = phone.shelf()
        val goesOn = CompletableDeferred<Unit>()
        val answers = ArrayDeque<suspend () -> Boolean>()
        val slow = object : RoadmapShelf by shelf {
            override suspend fun list(): ListMoment? = shelf.list()?.let { list ->
                object : ListMoment by list {
                    override suspend fun isOutdated() = answers.removeFirstOrNull()?.invoke() ?: false
                }
            }
        }
        val keeper = keeper(slow)
        keeper(shelf).plant("Original roadmap", "")

        // Each goes as far as it comes before the next line is reached.
        answers += { goesOn.await().let { false } }
        answers += { true }
        val changes = List(2) { launch(start = CoroutineStart.UNDISPATCHED) { keeper.readAgain() } }
        goesOn.complete(Unit)
        changes.joinAll()
        keeper.refreshList()
        assertEquals(listOf("Original roadmap"), keeper.roadmaps.listed.map { it.title })
    }

    // What the library could not do is told by its answer, whatever was asked.
    @Test
    fun `what fails while it is asked whether a list still stands is reported`() = runBlocking {
        val start = start(phone.newFolder("backed_up"), phone.newFolder("left_out"))
        val failure = Report("roadmap.is_outdated", Cause.Panic("watch.rs", 1u))
        val device = object : Device(start) {
            override fun areRoadmapsOutdated(roadmaps: HeldRoadmaps): OutdatedRead {
                val read = super.areRoadmapsOutdated(roadmaps)
                return read.copy(turn = read.turn.copy(reports = listOf(failure)))
            }
        }
        val told = mutableListOf<Report>()
        val list = checkNotNull(StoredRoadmap(PhoneDevice({ device }, told::add)).list())

        assertFalse(list.isOutdated())
        assertEquals(listOf(failure), told)
    }

    // The room turns to the first of the others then, so it is not to find the one that is gone.
    @Test
    fun `whoever hears that a roadmap is gone finds it in no list`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val gone = keeper.plant("Original roadmap", "")
        keeper.open(gone)

        val elsewhere = keeper(shelf)
        val deletion = (elsewhere.deletionOfRoadmap(gone) as Ended.Made).value
        assertEquals(done, elsewhere.delete(deletion))
        keeper.readAgain()

        assertEquals(Opening.Gone, keeper.roadmaps.open(gone))
        assertEquals(emptyList<Listing>() to null, keeper.roadmaps.run { listed to first })
    }

    @Test
    fun `what could not be read is asked for again after every change`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val roadmap = keeper.plant("Original roadmap", "")
        val shown = keeper.roadmaps
        shelf.opens = false

        assertEquals(Opening.Unread, shown.open(roadmap))
        keeper.readAgain()
        val second = keeper.roadmaps
        assertNotSame(shown, second)

        val elsewhere = keeper(shelf.shelf)
        assertEquals(done, elsewhere.create(NewStep(elsewhere.newStepId(roadmap), roadmap, "Big task")))
        keeper.readAgain()
        val third = keeper.roadmaps
        keeper.refreshList()
        assertSame(third, keeper.roadmaps)
        keeper.readAgain()
        assertNotSame(third, keeper.roadmaps)

        shelf.opens = true
        keeper.refreshList()
        assertEquals(Counts(0, 2), keeper.roadmaps.listed.single().counts)
        assertEquals(Counts(0, 2), keeper.open(roadmap).counts)
    }

    @Test
    fun `several steps are recoloured and deleted as they were chosen on the board`() = runBlocking {
        val keeper = keeper(phone.shelf())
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
        val keeper = keeper(phone.shelf())
        val roadmap = NewRoadmap(checkNotNull(keeper.newRoadmapId()), "Original roadmap", plan = null)
        val answers = listOf(keeper.create(roadmap), keeper.create(roadmap))
        assertEquals(listOf(done, done), answers)
        assertEquals(listOf(Listing(roadmap.id, "Original roadmap", Counts(0, 1))), keeper.roadmaps.listed)

        val step = NewStep(keeper.newStepId(roadmap.id), roadmap.id, "Big task")
        assertEquals(listOf(done, done), listOf(keeper.create(step), keeper.create(step)))
        assertEquals(listOf("Big task", "Original roadmap"), keeper.board(roadmap.id).upNext.titles.sortedBy { it })
    }

    @Test
    fun `two steps ticked off at once unlock what waits for both`() = runBlocking {
        val device = device(phone.newFolder("backed_up"), phone.newFolder("left_out"))
        val earlier = keeper(StoredRoadmap(device))
        val id = earlier.plant("Big task", "")
        val big = earlier.idOf(id, "Big task")
        val small = earlier.newStepId(id)
        earlier.create(NewStep(small, id, "Small task"))

        // The room makes no step that waits for two.
        val last = earlier.newStepId(id)
        device.Lane().ask {
            val opened = (it.openRoadmap(id).roadmap as AskedRoadmap.Open).roadmap
            val step = StoredNewStep(last, RoadmapHue.SKY, requires = listOf(big, small), opens = emptyList(), roadmap = null, links = emptyList())
            it.createStep(opened, TypedStep(step, "Last task", "", line = ""))
        }
        val keeper = keeper(StoredRoadmap(device))

        val ended = listOf(big, small).map { async { keeper.mark(id, it, isDone = true) } }.awaitAll()

        assertEquals(listOf(Ended.Made(emptySet()), Ended.Made(setOf(last))), ended)
        assertEquals(listOf("Big task", "Small task"), keeper.board(id).done.titles.sortedBy { it })
    }

    @Test
    fun `a plan is read back under the name typed, and copied steps are added in their order`() = runBlocking {
        val keeper = keeper(phone.shelf())
        assertNull(keeper.readPlan(" \n", into = null))
        val plan = checkNotNull(keeper.readPlan("# Original roadmap\n\n- [x] Big task\n- Small task\n", into = null))
        assertEquals(listOf("Original roadmap", 0, 1, 0, 3), plan.run { listOf(title, branches, done, notes, steps.count) })
        val start = PlannedStep("Renamed", Hue.Terracotta, StepState.UpNext)
        assertEquals(listOf(start), plan.named("Renamed").steps.window(0, 1))

        val id = checkNotNull(keeper.newRoadmapId())
        assertEquals(done, keeper.create(NewRoadmap(id, "Renamed", plan)))
        assertEquals(listOf("Renamed"), keeper.board(id).upNext.titles)

        val unnamed = checkNotNull(keeper.newRoadmapId())
        assertEquals(done, keeper.create(NewRoadmap(unnamed, " ", plan)))
        assertEquals("Original roadmap", keeper.open(unnamed).title)

        assertNull(keeper.readPlan(" \n", into = id))
        val copied = checkNotNull(keeper.readPlan("- New task\n- Last task\n", into = id))
        val added = (keeper.add(copied, id) as Ended.Made).value
        assertEquals(listOf("New task", "Last task").map { keeper.idOf(id, it) }, added)
    }

    @Test
    fun `a write whose end is not known is told by what stands afterwards`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Original roadmap", "")
        val start = keeper.idOf(id, "Original roadmap")
        val step = NewStep(keeper.newStepId(id), id, "Big task", requires = listOf(start))
        val another = NewRoadmap(checkNotNull(keeper.newRoadmapId()), "Second roadmap", plan = null)
        val copied = checkNotNull(keeper.readPlan("- Small task\n", into = id))
        shelf.isKnown = false

        suspend fun answers(): List<Ended<*>> {
            val ofStart = keeper.board(id).chosen(Choice(setOf(start)))
            return listOf(
                keeper.create(step),
                keeper.mark(id, start, isDone = true),
                keeper.recolour(id, ofStart, Hue.Plum),
                keeper.change(id, RoadmapChange.Rename(" Renamed ")),
                keeper.change(id, RoadmapChange.Share(isPublic = true)),
                keeper.create(another),
                keeper.delete(Deletion.OfRoadmap(another.id, "Second roadmap", openers = null, losesWords = false)),
            )
        }

        shelf.writes = false
        // What was never made is gone already.
        assertEquals(List(6) { Ended.NotWritten } + done, answers())
        assertEquals(Ended.NotWritten, keeper.add(copied, id))
        shelf.writes = true
        assertEquals(listOf(done, Ended.Made(setOf(step.id)), done, done, done, done, done), answers())

        val added = (keeper.add(copied, id) as Ended.Made).value
        assertEquals(listOf(keeper.idOf(id, "Small task")), added)
        val ofStep = (keeper.deletionOfStep(id, step.id) as Ended.Made).value
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.delete(ofStep))
        shelf.writes = true
        assertEquals(done, keeper.delete(ofStep))
    }

    @Test
    fun `folders hold what was made in them, and go on under a new name`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        assertEquals(listOf(done, done), listOf(" Work ", "Health").map { keeper.createFolder(it, roadmap = null) })
        val (health, work) = keeper.roadmaps.folders.map { it.folder }
        val id = checkNotNull(keeper.newRoadmapId())
        assertEquals(done, keeper.create(NewRoadmap(id, "Big roadmap", plan = null, folder = work.id)))
        keeper.plant("Small roadmap", "")

        assertEquals(done, keeper.renameFolder(work.id, "Office"))
        val renamed = Folder(work.id, "Office")
        assertEquals(listOf(ListedFolder(health, roadmaps = 0), ListedFolder(renamed, roadmaps = 1)), keeper.roadmaps.folders)
        assertEquals(mapOf("Big roadmap" to work.id, "Small roadmap" to null), keeper.roadmaps.listed.associate { it.title to it.folder })
        assertEquals(listOf("Big roadmap" to work.id), keeper.roadmaps.find("big").map { it.title to it.folder })
        assertEquals(renamed, keeper.roadmaps.standing(work))
        assertEquals(health, keeper.roadmaps.standing(Folder("f_00000000000000aa", "health")))
        assertNull(keeper.roadmaps.standing(Folder("f_00000000000000aa", "Work")))

        assertEquals(refused(Refusal.FolderNameTaken("Office")), keeper.createFolder("office", roadmap = null))
        assertEquals(refused(Refusal.FolderNameTaken("Health")), keeper.renameFolder(work.id, "HEALTH"))

        shelf.isKnown = false
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.createFolder("Reading", roadmap = null))
        assertEquals(Ended.NotWritten, keeper.renameFolder(work.id, "Health"))
        shelf.writes = true
        assertEquals(done, keeper.createFolder(" Reading ", roadmap = null))
        assertEquals(done, keeper.renameFolder(work.id, " Work "))
        assertEquals(listOf("Health", "Reading", "Work"), keeper.roadmaps.folders.map { it.folder.name })
    }

    @Test
    fun `a roadmap is moved from the list, from its own details and into a new folder, and both tell where it is`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Big roadmap", "")
        suspend fun places(): List<String?> {
            keeper.refreshList()
            val about = checkNotNull(keeper.open(id).about())
            val folders = keeper.roadmaps.folders.map { it.folder }
            assertEquals(folders, about.folders)
            return listOf(keeper.roadmaps.listed.single().folder, about.folder).map { id -> folders.find { it.id == id }?.name }
        }

        assertEquals(done, keeper.createFolder("Work", roadmap = id))
        assertEquals(listOf("Work", "Work"), places())
        assertEquals(done, keeper.createFolder("Health", roadmap = null))
        val (health, work) = keeper.roadmaps.folders.map { it.folder.id }

        assertEquals(done, keeper.file(id, health))
        assertEquals(listOf("Health", "Health"), places())
        assertEquals(done, keeper.change(id, RoadmapChange.File(folder = null)))
        assertEquals(listOf(null, null), places())
        assertEquals(refused(Refusal.FolderGone), keeper.file(id, "f_00000000000000aa"))
        assertEquals(refused(Refusal.FolderGone), keeper.change(id, RoadmapChange.File("f_00000000000000aa")))

        shelf.isKnown = false
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.file(id, work))
        assertEquals(Ended.NotWritten, keeper.change(id, RoadmapChange.File(work)))
        shelf.writes = true
        assertEquals(done, keeper.file(id, work))
        assertEquals(done, keeper.change(id, RoadmapChange.File(health)))
        assertEquals(listOf("Health", "Health"), places())
    }

    @Test
    fun `a folder's guide is joined with what was written meanwhile, and holds for each roadmap that is in it`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Big roadmap", "")
        assertEquals(done, keeper.createFolder("Work", roadmap = id))
        val work = keeper.roadmaps.folders.single().folder
        assertEquals("", keeper.roadmaps.guide(work))

        assertEquals(done, keeper.writeGuide(work.id, Typed("Weekdays only.", over = "")))
        assertEquals(done, keeper.writeGuide(work.id, Typed("Mornings first.", over = "")))
        val both = "Weekdays only.\n\nMornings first."
        assertEquals(both, keeper.roadmaps.guide(work))
        assertEquals(listOf(GuideAbove("Work", both)), keeper.open(id).about()?.above)

        shelf.isKnown = false
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.writeGuide(work.id, Typed("Evenings only.", over = both)))
        shelf.writes = true
        assertEquals(done, keeper.writeGuide(work.id, Typed("Evenings only.", over = both)))
        assertEquals("Evenings only.", keeper.roadmaps.guide(work))
        shelf.isKnown = true
        assertEquals(refused(Refusal.FolderGone), keeper.writeGuide("f_00000000000000aa", Typed("Evenings only.", over = "")))
    }

    @Test
    fun `a folder tells what goes with it, and is deleted alone or with the roadmaps that were asked about`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val big = keeper.plant("Big roadmap", "")
        val other = keeper.plant("Another roadmap", "")
        assertEquals(done, keeper.change(other, keeper.idOf(other, "Another roadmap"), StepChange.OpenRoadmap(big)))
        val note = StepWords(note = Typed("Big note", over = ""))
        assertEquals(done, keeper.keep(keeper.open(big), keeper.idOf(big, "Big roadmap"), note))

        assertEquals(done, keeper.createFolder("Health", roadmap = null))
        assertEquals(done, keeper.createFolder("Work", roadmap = big))
        val (health, work) = keeper.roadmaps.folders.map { it.folder }
        val ofHealth = Deletion.OfFolder(health, emptyList(), hasGuide = false, openers = 0, losesWords = false)
        val ofWork = Deletion.OfFolder(work, listOf(big), hasGuide = false, openers = 1, losesWords = true)
        assertEquals(Ended.Made(ofHealth), keeper.deletionOfFolder(health.id))
        assertEquals(Ended.Made(ofWork), keeper.deletionOfFolder(work.id))
        assertEquals(done, keeper.writeGuide(health.id, Typed("Sleep first.", over = "")))
        assertEquals(Ended.Made(ofHealth.copy(hasGuide = true)), keeper.deletionOfFolder(health.id))

        shelf.isKnown = false
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.delete(ofWork.folderOnly))
        shelf.writes = true
        assertEquals(done, keeper.delete(ofWork.folderOnly))
        assertEquals(mapOf<String?, String?>("Big roadmap" to null, "Another roadmap" to null), keeper.roadmaps.listed.associate { it.title to it.folder })
        assertEquals(refused(Refusal.FolderGone), keeper.deletionOfFolder(work.id))

        assertEquals(done, keeper.file(big, health.id))
        assertEquals(done, keeper.delete(ofHealth.copy(roadmaps = listOf(big))))
        assertEquals(listOf("Another roadmap"), keeper.roadmaps.listed.map { it.title })
        assertEquals(emptyList<ListedFolder>(), keeper.roadmaps.folders)
    }

    @Test
    fun `folders of one name are settled as the list shows them, and not again after a try that failed`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        suspend fun readTwins() {
            shelf.hasTwins = true
            keeper(shelf.shelf).plant("Another roadmap", "")
            keeper.readAgain()
            keeper.refreshList()
            untilAtRest()
        }

        readTwins()
        assertEquals(listOf(1, false), listOf(shelf.settlings, shelf.hasTwins))
        readTwins()
        assertEquals(listOf(2, false), listOf(shelf.settlings, shelf.hasTwins))

        shelf.isKnown = false
        shelf.writes = false
        readTwins()
        assertEquals(listOf(3, true), listOf(shelf.settlings, shelf.hasTwins))

        shelf.isKnown = true
        shelf.writes = true
        readTwins()
        assertEquals(listOf(3, true), listOf(shelf.settlings, shelf.hasTwins))
    }

    @Test
    fun `a folder that two phones made under one name becomes one on both by itself, with the guide of the younger one`() = runBlocking {
        val folders = listOf("first", "second").map(phone::newFolder)
        ServicesOnLoopback(folders).use { services ->
            val devices = folders.map { phoneDevice(it) }
            val keepers = devices.map { keeper(StoredRoadmap(it)) }
            for (keeper in keepers) assertEquals(done, keeper.createFolder("Work", roadmap = null))
            val younger = keepers.last().roadmaps.folders.single().folder.id
            assertEquals(done, keepers.last().writeGuide(younger, Typed("Weekdays only.", over = "")))

            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val drivers = devices.map { Driver(it, PlainNetwork(services.origin, lostAnswers = 0), sessions, { }, this) }
            drivers.forEach { it.start() }

            withTimeout(30_000) {
                while (true) {
                    for (driver in drivers) driver.hear(Heard.InFront)
                    for (keeper in keepers) {
                        keeper.readAgain()
                        keeper.refreshList()
                    }

                    val (first, second) = keepers.map { it.roadmaps }.map { roadmaps ->
                        roadmaps.folders.map { it to roadmaps.guide(it.folder) }
                    }
                    if (first == second && first.singleOrNull()?.second == "Weekdays only.") break
                    delay(200)
                }
            }
        }
        coroutineContext.job.cancelChildren()
    }

    // A phone that comes and goes out of reach of the services.
    private class Reach(private val network: Network) : Network by network {
        var isLost = false

        override suspend fun send(request: ServiceRequest) = if (isLost) null else network.send(request)

        // Over a socket it would hear of the other phone while it is lost.
        override suspend fun open(path: String, credential: Credential) = null
    }

    @Test
    fun `steps that met what another phone deleted are told of once, under the names around them`() = runBlocking {
        val folders = listOf("first", "second").map(phone::newFolder)
        ServicesOnLoopback(folders).use { services ->
            val devices = folders.map { phoneDevice(it) }
            val (here, there) = devices.map { keeper(StoredRoadmap(it)) }
            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val reach = Reach(PlainNetwork(services.origin, lostAnswers = 0))
            val mine = Driver(devices[0], reach, sessions, { }, this)
            val theirs = Driver(devices[1], PlainNetwork(services.origin, lostAnswers = 0), sessions, { }, this)
            val id = here.plant("Original roadmap", "- Big task\n  - Small task\n- Last task\n")
            val small = here.idOf(id, "Small task")
            val last = here.idOf(id, "Last task")

            suspend fun until(driver: Driver, isSo: suspend () -> Boolean) = withTimeout(30_000) {
                while (!isSo()) {
                    driver.hear(Heard.InFront)
                    for (keeper in listOf(here, there)) {
                        keeper.readAgain()
                        keeper.refreshList()
                    }
                    delay(200)
                }
            }

            suspend fun isOnServer(step: String) = withContext(Dispatchers.IO) { services.records("roadmap") }.any { it.endsWith(" node \"$step\"") }

            listOf(mine, theirs).forEach { it.start() }
            until(mine) { isOnServer(last) }
            until(theirs) { (there.roadmaps.open(id) as? Opening.Read)?.roadmap?.counts?.total == 4 }

            reach.isLost = true
            val deletion = (there.deletionOfSteps(id, there.board(id).chosen(Choice(setOf(small, last)))) as Ended.Made).value
            assertEquals(done, there.delete(deletion))
            theirs.hear(Heard.Behind)
            until(theirs) { !isOnServer(small) && !isOnServer(last) }

            val made = checkNotNull(here.newStepId(id))
            assertEquals(done, here.create(NewStep(made, id, "New task", requires = listOf(small))))
            assertEquals(emptyList<LandedStep>(), here.open(id).landed)

            reach.isLost = false
            until(mine) { here.open(id).landed.isNotEmpty() }
            assertEquals(done, here.change(id, last, StepChange.Rename("Renamed")))
            val landed = here.open(id).landed
            val madeAt = checkNotNull((landed.first().meeting as Meeting.Follows).madeAt)
            val follows = Meeting.Follows(listOf(small), listOf("Small task"), listOf("Big task"), madeAt)
            assertEquals(listOf(LandedStep(made, "New task", follows), LandedStep(last, "Renamed", Meeting.CameBack)), landed)
            assertEquals(emptyList<LandedStep>(), there.open(id).landed)

            assertEquals(done, here.clearLanded(id, landed.first()))
            assertEquals(landed.drop(1), here.open(id).landed)
            assertEquals(done, here.clearLanded(id, landed.last()))
            assertEquals(emptyList<LandedStep>(), here.open(id).landed)
        }
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `roadmaps that could not be read are opened when a person asks again`() = runBlocking {
        val shelf = phone.shelf()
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
        val shelf = phone.shelf()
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
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val limits = Limits(
            stepTitle = 200,
            description = 16000,
            roadmapTitle = 200,
            note = 16000,
            subtask = 200,
            linkTitle = 200,
            guide = 5000,
            kindName = 24,
            kindDescription = 80,
            folderName = 200,
        )
        assertEquals(limits, shelf.limits)
        val id = keeper.plant("Original roadmap", "")

        val unfit = NewStep(keeper.newStepId(id), id, "a".repeat(201))
        val alone = keeper.newRoadmapId().let { NewRoadmap(checkNotNull(it), " ", plan = null) }
        val refusals = listOf(
            keeper.create(unfit),
            keeper.create(alone),
            keeper.create(unfit.copy(title = "Big task", requires = listOf("missing"))),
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
            RoadmapRefusal.PageText(StepPagePart.NOTE, blank) to Refusal.Unfit,
            RoadmapRefusal.NoAddress to Refusal.Unfit,
            RoadmapRefusal.LinksFull to Refusal.ChangedElsewhere,
            RoadmapRefusal.ClosesLoop("big") to Refusal.ChangedElsewhere,
            RoadmapRefusal.RoadmapGone("big") to Refusal.ChangedElsewhere,
            RoadmapRefusal.FolderGone("work") to Refusal.FolderGone,
            RoadmapRefusal.FoldersFull to Refusal.FullOfFolders,
            RoadmapRefusal.FolderName(blank) to Refusal.Other,
            RoadmapRefusal.FolderNameTaken("Work") to Refusal.FolderNameTaken("Work"),
            RoadmapRefusal.LeadsBack("big", LeadsBack.THIS) to Refusal.IsThisRoadmap,
            RoadmapRefusal.LeadsBack("big", LeadsBack.HOLDS) to Refusal.HoldsThisRoadmap,
            RoadmapRefusal.LeadsBack("big", LeadsBack.OPENS) to Refusal.OpensThisRoadmap,
            RoadmapRefusal.Overtaken("Big task") to Refusal.Overtaken,
            RoadmapRefusal.StepTaken("big") to Refusal.Other,
            RoadmapRefusal.RoadmapTaken("big") to Refusal.Other,
        )
        assertEquals(said, said.keys.associateWith(::shownRefusal))
    }

    @Test
    fun `only a roadmap that can be gone into says how far it is`() {
        fun shown(state: OpenedRoadmapState) =
            shownOpening(StoredOpening("away", "Second roadmap", isOwned = false, home = "", hasNamesake = true, state, RoadmapCounts(1u, 2u)))
        fun expected(state: OpenedState, counts: Counts? = null) = OpenedRoadmap("away", "Second roadmap", counts, state, hasNamesake = true)

        val states = mapOf(
            OpenedRoadmapState.HERE to expected(OpenedState.Readable, Counts(1, 2)),
            OpenedRoadmapState.LOOPS_BACK to expected(OpenedState.LoopsBack),
            OpenedRoadmapState.ON_ITS_WAY to expected(OpenedState.OnItsWay),
            OpenedRoadmapState.NOT_KNOWN to expected(OpenedState.Missing),
            OpenedRoadmapState.GONE to expected(OpenedState.Missing),
        )
        assertEquals(states, OpenedRoadmapState.entries.associateWith(::shown))
    }

    @Test
    fun `what a roadmap waits for is shown as the store says it`() {
        val said = mapOf(
            StoredAwaits.ANSWERS to Awaits.Answers,
            StoredAwaits.NETWORK to Awaits.Network,
            StoredAwaits.SIGN_IN to Awaits.SignIn,
            StoredAwaits.UPDATE to Awaits.Update,
        )
        assertEquals(said, StoredAwaits.entries.associateWith(::shownAwaits))
    }

    @Test
    fun `whoever is not signed in waits for nothing, and a room with nothing in it is empty`() = runBlocking {
        val keeper = keeper(phone.shelf())
        assertEquals(emptyList<Listing>() to null, keeper.roadmaps.listed to keeper.roadmaps.awaits)
        assertEquals(Opening.Gone, keeper.roadmaps.open("t_0000000000000001"))

        val id = keeper.plant("Original roadmap", "")
        assertEquals(listOf(id to false), keeper.roadmaps.listed.map { it.id to it.isOnItsWay })
        assertNull(keeper.roadmaps.awaits)
    }

    @Test
    fun `what the library says of a change set aside, and of a day, is shown under the same name`() {
        fun name(stored: Enum<*>) = stored.name.split('_').joinToString("") { it.lowercase().replaceFirstChar(Char::uppercase) }

        assertEquals(StoredReason.entries.map(::name), StoredReason.entries.map { shownReason(it).name })
        assertEquals(StoredDeed.entries.map(::name), StoredDeed.entries.map { shownDeed(it).name })
        assertEquals(ActivityDayName.entries.map(::name), ActivityDayName.entries.map { shownDayName(it).name })
    }
}
