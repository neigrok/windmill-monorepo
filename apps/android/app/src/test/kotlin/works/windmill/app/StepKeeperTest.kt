package works.windmill.app

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.LinkedSide
import works.windmill.roadmap.kept.LinkedStep
import works.windmill.roadmap.kept.NewLink
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.NoteBlock
import works.windmill.roadmap.kept.NoteRun
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepChoices
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedAddress
import works.windmill.roadmap.kept.TypedLine

// The page of a step, over the library and a store of its own, as in the app.
class StepKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    private suspend fun RoadmapKeeper.page(roadmap: String, step: String): StepPage = checkNotNull(open(roadmap).page(step))

    private suspend fun RoadmapKeeper.choices(roadmap: String, step: String, side: LinkedSide, leading: List<String>): StepChoices =
        checkNotNull(open(roadmap).choices(LinkedStep.Standing(step), side, "", leading))

    private val StepChoices.titles
        get() = offered.window(0, 50).map { "${it.step.row.title}${if (it.isLinked) ", linked" else ""}" }

    private fun subtask(text: String) = StepWords(line = TypedLine(LineTarget.NewSubtask, Typed(text, "")))

    @Test
    fun `words that were not saved are there when the app is opened again, and a save lets go of those it saved`() = runBlocking {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val before = keeper(shelf(backedUp, leftOut))
        val id = before.plant("Original roadmap", "")
        val step = before.idOf(id, "Original roadmap")
        // An emoji whose second half was deleted, as a keyboard may leave it.
        val note = StepWords(note = Typed("Buy **rope** \uD83D", ""))
        val description = StepWords(description = Typed("Read the big book", ""))
        assertEquals(done, before.keep(before.open(id), step, note.with(description)))
        assertEquals(listOf("", ""), before.page(id, step).run { listOf(this.description, beside.note) })

        val keeper = keeper(shelf(backedUp, leftOut))
        val kept = StepWords(note = Typed("Buy **rope** \uFFFD", ""))
        assertEquals(kept.with(description), keeper.page(id, step).unsaved)
        assertEquals(true, (keeper.deletionOfRoadmap(id) as Ended.Made<Deletion.OfRoadmap>).value.losesWords)

        val saved = (keeper.save(id, step, note, left = description) as Ended.Made).value
        assertEquals(keeper.page(id, step), saved)
        assertEquals(listOf("Buy **rope** \uFFFD", "", description), saved?.run { listOf(beside.note, this.description, unsaved) })
        assertEquals("Buy rope \uFFFD", saved?.beside?.noteBlocks?.single()?.lines?.single()?.joinToString("") { it.text })

        assertEquals(StepWords(), (keeper.save(id, step, description, StepWords()) as Ended.Made).value?.unsaved)
        assertEquals(false, (keeper.deletionOfRoadmap(id) as Ended.Made<Deletion.OfRoadmap>).value.losesWords)
    }

    @Test
    fun `a save that finds the step changed keeps both long texts, and says what stands in the place of a line`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Original roadmap", "")
        val step = keeper.idOf(id, "Original roadmap")
        val opened = "Big task\n\nSmall task"
        val described = { text: String, over: String -> StepWords(description = Typed(text, over)) }
        keeper.save(id, step, described(opened, ""), StepWords())

        keeper.save(id, step, described("Big task, done elsewhere\n\nSmall task", opened), StepWords())
        val mine = StepWords(name = Typed("Mine", "Original roadmap"), description = Typed("Big task\n\nSmall task, mine", opened))
        assertEquals(done, keeper.change(id, step, StepChange.Rename("Theirs")))
        assertEquals(refused(Refusal.Overtaken), keeper.save(id, step, mine, StepWords()))
        assertEquals(listOf("Theirs", mine), keeper.page(id, step).run { listOf(this.step.row.title, unsaved) })

        val again = (keeper.save(id, step, mine.copy(name = Typed("Mine", "Theirs")), StepWords()) as Ended.Made).value
        assertEquals(
            listOf("Mine", "Big task, done elsewhere\n\nSmall task, mine", StepWords()),
            again?.run { listOf(this.step.row.title, description, unsaved) },
        )
    }

    @Test
    fun `a card takes subtasks and links, and each of them is changed at a tap`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Original roadmap", "")
        val step = keeper.idOf(id, "Original roadmap")
        assertEquals(TypedAddress("https://example.com/rope", isWhole = true), keeper.address(" https://example.com/rope "))
        assertNull(keeper.address("Big task"))

        keeper.save(id, step, subtask("Big task"), StepWords())
        keeper.save(id, step, subtask("Small task"), StepWords())
        val typed = TypedLine(LineTarget.NewLink, Typed("https://example.com/rope", ""))
        val page = (keeper.save(id, step, StepWords(line = typed), StepWords()) as Ended.Made).value
        val (big, small) = checkNotNull(page).beside.subtasks
        val link = page.beside.links.single()
        assertEquals(listOf("Big task", "Small task", "example.com"), listOf(big.label, small.label, link.link.name))

        val renamed = StepWords(line = TypedLine(LineTarget.OfOwnLink(link.id), Typed("Rope", "")))
        keeper.save(id, step, renamed, StepWords())
        val shared = StepChange.AddLink("https://example.com/map", "Map")
        for (change in listOf(StepChange.TickSubtask(big.id, isDone = true), StepChange.DeleteSubtask(small.id), shared)) {
            assertEquals(done, keeper.change(id, step, change))
        }
        val changed = keeper.page(id, step)
        assertEquals(listOf(big.copy(isDone = true)), changed.beside.subtasks)
        assertEquals(listOf("Map", "Rope"), (changed.links + changed.beside.links.map { it.link }).map { it.name })

        val map = changed.links.single()
        assertEquals(done, keeper.change(id, step, StepChange.RetitleLink(map, "Chart")))
        assertEquals("Chart", keeper.page(id, step).links.single().name)
        assertEquals(done, keeper.change(id, step, StepChange.DeleteLink(map.copy(title = "Chart"))))
        assertEquals(done, keeper.change(id, step, StepChange.DeleteOwnLink(link.id)))
        assertEquals(done, keeper.change(id, step, StepChange.Recolour(Hue.Plum)))
        assertEquals(listOf(0, 0, Hue.Plum), keeper.page(id, step).run { listOf(links.size, beside.links.size, this.step.row.kind.hue) })
    }

    @Test
    fun `steps are linked on both sides, the ones that would close a loop apart`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("", "# Original roadmap\n\n- Big task\n- Small task\n- Last task\n")
        val (start, big, small, last) = listOf("Original roadmap", "Big task", "Small task", "Last task").map { keeper.idOf(id, it) }

        assertEquals(done, keeper.change(id, small, StepChange.Require(big, isLinked = true)))
        assertEquals(done, keeper.change(id, small, StepChange.Open(last, isLinked = true)))
        val page = keeper.page(id, small)
        assertEquals(listOf(start, big), page.waits.map { it.row.id })
        assertEquals(listOf(last to StepState.Locked), page.opens.map { it.row.id to it.state })

        val requires = keeper.choices(id, small, LinkedSide.Requires, leading = listOf(big))
        assertEquals(listOf("Big task, linked", "Original roadmap, linked"), requires.titles)
        assertEquals(listOf("Last task"), requires.looping.window(0, 50).map { it.row.title })
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.change(id, small, StepChange.Require(last, isLinked = true)))

        assertEquals(done, keeper.change(id, small, StepChange.Open(last, isLinked = false)))
        assertEquals(listOf("Last task"), keeper.choices(id, small, LinkedSide.Opens, emptyList()).titles)
        assertNull(keeper.open(id).page("missing"))
        assertNull(keeper.open(id).choices(LinkedStep.Standing("missing"), LinkedSide.Opens, "", emptyList()))
    }

    @Test
    fun `a new step shows its places as they are chosen, and is made in all of them`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val other = keeper.plant("Other roadmap", "")
        val id = keeper.plant("", "# Original roadmap\n\n- Big task\n- Small task\n")
        val (start, big, small) = listOf("Original roadmap", "Big task", "Small task").map { keeper.idOf(id, it) }
        val open = keeper.open(id)

        val step = NewStep(checkNotNull(keeper.newStepId(id)), id, "New task")
        assertEquals(listOf(Hue.Sky, StepState.UpNext), checkNotNull(open.page(step)).step.run { listOf(row.kind.hue, state) })

        val link = NewLink("https://example.com/map", "Map")
        val placed = step.copy(hue = Hue.Plum, requires = listOf(big), opens = listOf(small), opened = other, links = listOf(link))
        val page = checkNotNull(open.page(placed))
        assertEquals(StepState.Locked, page.step.state)

        val requires = checkNotNull(open.choices(LinkedStep.New(placed), LinkedSide.Requires, "", emptyList()))
        assertEquals(listOf("Original roadmap", "Big task, linked"), requires.titles)
        assertEquals(listOf("Small task"), requires.looping.window(0, 50).map { it.row.title })

        assertEquals(done, keeper.create(placed))
        for (shown in listOf(page, keeper.page(id, step.id))) {
            assertEquals(listOf(big) to listOf(small), shown.requires.map { it.row.id } to shown.opens.map { it.row.id })
            assertEquals(listOf(Hue.Plum, "Other roadmap"), shown.step.row.run { listOf(kind.hue, opens?.title) })
            assertEquals(listOf("Map" to "example.com"), shown.links.map { it.name to it.host })
        }

        val looping = NewStep(checkNotNull(keeper.newStepId(id)), id, "Looping task", requires = listOf(small), opens = listOf(start))
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.create(looping))
    }

    @Test
    fun `a save or a change whose end is not known is told by what stands afterwards`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Original roadmap", "")
        val step = keeper.idOf(id, "Original roadmap")
        val rename = StepChange.Rename("Big task")
        shelf.isKnown = false

        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.save(id, step, subtask("Small task"), StepWords()))
        assertEquals(Ended.NotWritten, keeper.change(id, step, rename))

        shelf.writes = true
        assertEquals(done, keeper.change(id, step, rename))
        // The words are kept, and nobody can say so, so nothing is saved over them.
        assertEquals(Ended.NotWritten, keeper.save(id, step, subtask("Small task"), StepWords()))
        assertEquals(subtask("Small task"), keeper.page(id, step).unsaved)
    }

    @Test
    fun `a note reads without its marks`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Original roadmap", "")
        val step = keeper.idOf(id, "Original roadmap")
        val note = StepWords(note = Typed("Buy rope\n\n- Big task\n- [Map](https://example.com/map)", ""))

        val page = (keeper.save(id, step, note, StepWords()) as Ended.Made).value

        val address = "https://example.com/map"
        val expected = listOf(
            NoteBlock(isList = false, listOf(listOf(NoteRun("Buy rope")))),
            NoteBlock(isList = true, listOf(listOf(NoteRun("Big task")), listOf(NoteRun("Map", opens = address)))),
        )
        assertEquals(expected, page?.beside?.noteBlocks)
    }
}
