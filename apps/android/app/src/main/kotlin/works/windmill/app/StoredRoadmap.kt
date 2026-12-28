package works.windmill.app

import java.time.Instant
import works.windmill.core.AskedRoadmap
import works.windmill.core.BoardColumnName
import works.windmill.core.BoardOrder as StoredOrder
import works.windmill.core.BoardQuery as StoredQuery
import works.windmill.core.BoardStep
import works.windmill.core.ColumnShape
import works.windmill.core.Device
import works.windmill.core.FoundLine
import works.windmill.core.HeldBoard
import works.windmill.core.HeldChoice
import works.windmill.core.HeldPaste
import works.windmill.core.HeldPlan
import works.windmill.core.HeldRoadmap
import works.windmill.core.HeldRoadmaps
import works.windmill.core.LandingStep
import works.windmill.core.ListedRoadmap
import works.windmill.core.OpenedRoadmap as StoredOpening
import works.windmill.core.OpenedRoadmapState
import works.windmill.core.PlanCounts
import works.windmill.core.RoadmapAnswer
import works.windmill.core.RoadmapCounts
import works.windmill.core.RoadmapEnd as StoredEnd
import works.windmill.core.RoadmapHue
import works.windmill.core.RoadmapMade
import works.windmill.core.RoadmapOpeners
import works.windmill.core.RoadmapRefusal
import works.windmill.core.StepKind
import works.windmill.core.StepLosses
import works.windmill.core.StepMark
import works.windmill.core.TypedStep
import works.windmill.core.readPlan as readText
import works.windmill.core.roadmapLimits
import works.windmill.roadmap.kept.Belongings
import works.windmill.roadmap.kept.Board
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Excerpt
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.Landing
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Openers
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.Rows
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.Steps
import works.windmill.roadmap.kept.Subtree
import works.windmill.roadmap.kept.Unlocks

// The roadmaps in the phone's store.
class StoredRoadmap(private val phone: PhoneDevice) : RoadmapShelf {
    private val lane = phone.Lane()

    // A map is laid out, and its names placed as it moves, while the other lane writes.
    private val mapLane = phone.Lane()

    override val limits by lazy {
        val limits = roadmapLimits()
        Limits(
            stepTitle = limits.stepNameLength.toInt(),
            description = limits.descriptionLength.toInt(),
            roadmapTitle = limits.nameLength.toInt(),
        )
    }

    override suspend fun list(): ListMoment? {
        val read = lane.ask(Device::roadmaps)
        phone.tell(read.turn)
        val held = read.roadmaps ?: return null

        val first = lane.ask { it.firstRoadmap(held) }
        phone.tell(first.turn)

        return ReadList(held, lane.ask { held.listed(words = "") }.map(::shownListing), first.id)
    }

    override suspend fun open(roadmap: String): Asked {
        val (asked, turn) = lane.ask { device ->
            val read = device.openRoadmap(roadmap)
            val asked = when (val stands = read.roadmap) {
                is AskedRoadmap.Open -> Asked.Read(ReadRoadmap(stands.roadmap))
                AskedRoadmap.Missing -> Asked.Gone
                AskedRoadmap.OnItsWay, AskedRoadmap.NotRead -> Asked.Unread
            }
            asked to read.turn
        }
        phone.tell(turn)

        return asked
    }

    override suspend fun keepLast(roadmap: String) = phone.tell(lane.ask { it.keepLastRoadmap(roadmap) })

    override suspend fun readPlan(text: String): Plan? {
        if (text.isBlank()) return null

        return lane.ask { StoredPlan(readText(text)) }
    }

    private inner class ReadList(
        private val held: HeldRoadmaps,
        override val listed: List<Listing>,
        override val first: String?,
    ) : ListMoment {
        override fun find(words: String) = held.listed(words).map(::shownListing)

        override suspend fun newRoadmapId() = minted { it.mintRoadmapId(held) }

        // An empty plan is of the one step that has the roadmap's name.
        override suspend fun create(roadmap: NewRoadmap): RoadmapEnd<Unit> = done { device ->
            val plan = (roadmap.plan as StoredPlan?)?.held ?: readText("")
            device.createRoadmap(held, roadmap.id, plan, roadmap.title)
        }

        override suspend fun deletion(roadmap: String): Ended<Deletion.OfRoadmap> {
            val listing = listed.find { it.id == roadmap } ?: return Ended.Refused(Refusal.ChangedElsewhere)
            val read = lane.ask { it.roadmapLosses(roadmap) }
            phone.tell(read.turn)
            val losses = read.losses ?: return Ended.NotWritten

            return Ended.Made(Deletion.OfRoadmap(roadmap, listing.title, shownOpeners(losses.openers), LOSES_WORDS))
        }

        override suspend fun delete(roadmap: String) = done { it.deleteRoadmap(held, roadmap) }
    }

    private inner class ReadRoadmap(val held: HeldRoadmap) : RoadmapMoment {
        override val roadmap = Opened(held)

        override suspend fun newStepId() = minted { it.mintStepId(held) }

        override suspend fun holds(step: String) = lane.ask { held.step(step) != null }

        override suspend fun isDone(step: String) = lane.ask { held.step(step)?.column == BoardColumnName.DONE }

        override suspend fun unlocks(step: String) = lane.ask { held.unlocks(step).toSet() }

        override suspend fun stepsSince(earlier: RoadmapMoment) =
            lane.ask { held.stepsSince((earlier as ReadRoadmap).held) }

        override suspend fun mark(step: String, isDone: Boolean): RoadmapEnd<Set<String>> {
            val unlocked = if (isDone) unlocks(step) else emptySet()
            val answer = lane.ask { it.markStep(held, step, if (isDone) StepMark.COMPLETE else StepMark.RESET) }

            return end(answer) { unlocked }
        }

        override suspend fun create(step: NewStep) = done { device ->
            val follows = listOfNotNull(step.after)
            val typed = TypedStep(step.id, step.title, step.description, held.landing(follows).hue, follows)
            device.createStep(held, typed)
        }

        override suspend fun recolour(steps: Set<String>, hue: Hue) = done { it.recolorSteps(held, steps.toList(), storedHue(hue)) }

        override suspend fun deletionOfStep(step: String): Ended<Deletion> = losses(listOf(step)) { losses ->
            val owned = losses.owned.firstOrNull()?.let { roadmap -> Subtree(roadmap.steps?.toInt()) }
            val own = Belongings(owned, hasNote = losses.notes > 0u, losses.subtasks.toInt(), losses.links.toInt())
            val title = held.step(step)?.name?.ifBlank { null }

            Deletion.OfStep(roadmap.id, step, title, own, shownOpeners(losses.openers), LOSES_WORDS)
        }

        override suspend fun deletionOfSteps(chosen: Chosen): Ended<Deletion> {
            val steps = steps(chosen).toList()
            if (steps.size == 1) return deletionOfStep(steps.single())

            return losses(steps) { losses ->
                val owned = losses.owned.singleOrNull()?.title?.ifBlank { null }
                Deletion.OfSteps(roadmap.id, chosen, losses.owned.size, owned, LOSES_WORDS)
            }
        }

        private suspend fun losses(steps: List<String>, deletion: (StepLosses) -> Deletion): Ended<Deletion> {
            val read = lane.ask { it.stepLosses(held, steps) }
            phone.tell(read.turn)
            val losses = read.losses ?: return Ended.NotWritten

            return when {
                losses.steps == 0u -> Ended.Refused(Refusal.ChangedElsewhere)
                losses.keepsStart -> Ended.Refused(Refusal.KeepsOneStart)
                else -> Ended.Made(deletion(losses))
            }
        }

        override suspend fun delete(steps: Set<String>) = done { it.deleteSteps(held, steps.toList()) }

        override suspend fun steps(chosen: Chosen) = lane.ask { (chosen as StoredChosen).held.steps().toSet() }

        override suspend fun rename(title: String) = done { it.renameRoadmap(held, title) }

        override suspend fun readPlan(text: String): Plan? = lane.ask { held.readPasted(text)?.let(::StoredPaste) }

        override suspend fun add(plan: Plan) = end(lane.ask { it.pasteSteps(held, (plan as StoredPaste).held) }) { made ->
            when (made) {
                is RoadmapMade.Steps -> made.ids
                is RoadmapMade.Roadmap, RoadmapMade.Nothing -> emptyList()
            }
        }
    }

    private suspend fun minted(mint: (Device) -> RoadmapAnswer): String? {
        val end = end(lane.ask(mint)) { made ->
            when (made) {
                is RoadmapMade.Roadmap -> made.id
                is RoadmapMade.Steps -> made.ids.single()
                RoadmapMade.Nothing -> null
            }
        }

        return (end as? RoadmapEnd.Done)?.made
    }

    // What the room has an id for already was made under it by the same tap, whose answer was lost.
    private suspend fun done(act: (Device) -> RoadmapAnswer): RoadmapEnd<Unit> {
        val answer = lane.ask(act)
        val refusal = (answer.end as? StoredEnd.Refused)?.refusal
        if (refusal is RoadmapRefusal.RoadmapTaken || refusal is RoadmapRefusal.StepTaken) {
            phone.tell(answer.turn)
            return RoadmapEnd.Done(Unit)
        }

        return end(answer) { }
    }

    private fun <T> end(answer: RoadmapAnswer, made: (RoadmapMade) -> T): RoadmapEnd<T> {
        phone.tell(answer.turn)

        return when (val end = answer.end) {
            is StoredEnd.Done -> RoadmapEnd.Done(made(end.made))
            is StoredEnd.Refused -> RoadmapEnd.Refused(shownRefusal(end.refusal))
            StoredEnd.NotWritten -> RoadmapEnd.NotWritten
            StoredEnd.NotKnown -> RoadmapEnd.NotKnown
        }
    }

    // What the bar and the menus say is read with it, and the rows stay in the library.
    private inner class Opened(private val held: HeldRoadmap) : OpenRoadmap {
        private val head = held.head()

        override val id = head.id
        override val title = head.title.ifBlank { null }
        override val counts = shownCounts(head.counts)
        override val takesSteps = head.takesSteps
        override val kinds = held.kinds().map(::shownKind)
        override val kindsInUse = held.filters().map(::shownKind)

        private val kindByHue = kinds.associateBy(Kind::hue)

        override suspend fun board(query: BoardQuery) = lane.ask { StoredBoard(held.board(storedQuery(query)), kindByHue) }

        override suspend fun graph(earlier: Graph?): Graph? {
            val last = earlier as StoredGraph?
            val (graph, turn) = mapLane.ask { device ->
                val read = device.roadmapGraph(held, last?.held)
                read.graph?.let { StoredGraph(it, kindByHue, mapLane, last) } to read.turn
            }
            phone.tell(turn)

            return graph
        }

        override suspend fun landing(after: String?): Landing {
            val landing = lane.ask { held.landing(listOfNotNull(after)) }
            return Landing(shownState(landing.column), shownHue(landing.hue), landing.waits.size, landing.waits.singleOrNull()?.ifBlank { null })
        }
    }

    private companion object {
        // Words wait unsaved on a step's page alone, which step 15 of android.md §12 brings.
        const val LOSES_WORDS = false
    }
}

// A Board that the library keeps, so a window of it is read from memory.
private class StoredBoard(private val held: HeldBoard, private val kinds: Map<Hue, Kind>) : Board {
    private val shape = held.shape()

    override val upNext = Group(BoardColumnName.UP_NEXT, shape.upNext)
    override val locked = Group(BoardColumnName.LOCKED, shape.locked)
    override val done = Group(BoardColumnName.DONE, shape.done)
    override val hidesRevealed = !shape.revealing.isNullOrEmpty()

    override fun chosen(choice: Choice) = StoredChosen(held.chosen(choice.steps.toList(), choice.isAllBut), kinds)

    inner class Group(private val column: BoardColumnName, shape: ColumnShape) : Steps {
        override val count = shape.count.toInt()

        override fun window(first: Int, size: Int) =
            held.window(column, first.toUInt(), size.toUInt()).map { shownRow(it, kinds) }

        override fun place(step: String) = held.place(step)?.takeIf { it.column == column }?.index?.toInt()
    }
}

private class StoredChosen(val held: HeldChoice, named: Map<Hue, Kind>) : Chosen {
    private val shape = held.shape()
    private val worn = shape.hues.map { named.getValue(shownHue(it)) }

    override val count = shape.count.toInt()
    override val isEverything = shape.isEverything
    override val kind = worn.singleOrNull()
    override val kinds = worn.size
}

private abstract class WrittenPlan(counts: PlanCounts) : Plan {
    override val branches = counts.branches.toInt()
    override val done = counts.done.toInt()
    override val notes = counts.notes.toInt()

    override val steps = object : Rows<PlannedStep> {
        override val count = counts.steps.toInt()

        override fun window(first: Int, size: Int) = landing(first.toUInt(), size.toUInt()).map { step ->
            PlannedStep(step.name.ifBlank { null }, shownHue(step.hue), shownState(step.column))
        }
    }

    protected abstract fun landing(first: UInt, count: UInt): List<LandingStep>
}

private class StoredPlan(val held: HeldPlan, private val name: String = "") : WrittenPlan(held.counts()) {
    override val title = held.title().ifBlank { null }

    override fun named(title: String) = StoredPlan(held, title)

    override fun landing(first: UInt, count: UInt) = held.window(name, first, count)
}

private class StoredPaste(val held: HeldPaste) : WrittenPlan(held.counts()) {
    override val title = null

    override fun named(title: String) = this

    override fun landing(first: UInt, count: UInt) = held.window(first, count)
}

private fun storedQuery(query: BoardQuery) = StoredQuery(
    order = when (query.order) {
        BoardOrder.Nearest -> StoredOrder.NEAREST
        BoardOrder.Newest -> StoredOrder.NEWEST
        BoardOrder.Oldest -> StoredOrder.OLDEST
    },
    hues = query.kinds.map(::storedHue),
    words = query.words,
    branch = query.branch,
    isDoneExpanded = query.isDoneUnfolded,
    revealed = query.revealed,
)

private fun shownListing(held: ListedRoadmap) = Listing(held.id, held.title?.ifBlank { null }, held.counts?.let(::shownCounts))

private fun shownCounts(held: RoadmapCounts) = Counts(held.done.toInt(), held.total.toInt())

private fun shownKind(held: StepKind) = Kind(shownHue(held.hue), held.name.ifBlank { null })

internal fun shownRow(held: BoardStep, kinds: Map<Hue, Kind>) = StepRow(
    held.id,
    held.name.ifBlank { null },
    kinds.getValue(shownHue(held.hue)),
    held.found?.let(::shownExcerpt),
    held.unlocks?.let { Unlocks(it.firstName.ifBlank { null }, it.others.toInt()) },
    held.opens?.let(::shownOpening),
    held.stepsToGo?.toInt(),
    held.completedAt?.let { Instant.ofEpochMilli(it.toLong()) },
    canBeDeleted = !held.isKept,
)

private fun shownExcerpt(line: FoundLine): Excerpt {
    val start = line.before.length

    return Excerpt(line.before + line.found + line.after, start until start + line.found.length)
}

internal fun shownOpening(held: StoredOpening): OpenedRoadmap {
    val state = when (held.state) {
        OpenedRoadmapState.HERE -> OpenedState.Readable
        OpenedRoadmapState.LOOPS_BACK -> OpenedState.LoopsBack
        OpenedRoadmapState.ON_ITS_WAY -> OpenedState.Unread
        OpenedRoadmapState.NOT_KNOWN, OpenedRoadmapState.GONE -> OpenedState.Missing
    }
    val counts = held.counts?.takeIf { state == OpenedState.Readable }

    return OpenedRoadmap(held.id, held.title?.ifBlank { null }, counts?.let(::shownCounts), state)
}

// None where no step opens it, and where it cannot be told while a roadmap is still on its way.
private fun shownOpeners(held: RoadmapOpeners?): Openers? {
    if (held == null || held.steps == 0u) return null
    val named = held.roadmaps.take(2).mapNotNull { it?.ifBlank { null } }

    return Openers(held.steps.toInt(), held.roadmaps.size, named, held.opensUnder)
}

private fun shownState(column: BoardColumnName): StepState = when (column) {
    BoardColumnName.UP_NEXT -> StepState.UpNext
    BoardColumnName.LOCKED -> StepState.Locked
    BoardColumnName.DONE -> StepState.Done
}

internal fun shownHue(hue: RoadmapHue): Hue = when (hue) {
    RoadmapHue.TERRACOTTA -> Hue.Terracotta
    RoadmapHue.OLIVE -> Hue.Olive
    RoadmapHue.GOLD -> Hue.Gold
    RoadmapHue.BRICK -> Hue.Brick
    RoadmapHue.SKY -> Hue.Sky
    RoadmapHue.PLUM -> Hue.Plum
}

private fun storedHue(hue: Hue): RoadmapHue = when (hue) {
    Hue.Terracotta -> RoadmapHue.TERRACOTTA
    Hue.Olive -> RoadmapHue.OLIVE
    Hue.Gold -> RoadmapHue.GOLD
    Hue.Brick -> RoadmapHue.BRICK
    Hue.Sky -> RoadmapHue.SKY
    Hue.Plum -> RoadmapHue.PLUM
}

// A step or a hue that is no more as it was when the room was read has been changed elsewhere. The other bounds are those
// of texts, which no roadmap holds past them.
internal fun shownRefusal(refusal: RoadmapRefusal): Refusal = when (refusal) {
    is RoadmapRefusal.Full -> Refusal.Full
    RoadmapRefusal.KeepsStart -> Refusal.KeepsOneStart
    is RoadmapRefusal.StepGone, is RoadmapRefusal.OpensRoadmap, RoadmapRefusal.OwnedByStep, is RoadmapRefusal.HueWorn ->
        Refusal.ChangedElsewhere
    RoadmapRefusal.Loop, is RoadmapRefusal.Name, is RoadmapRefusal.KindText, is RoadmapRefusal.StepName,
    is RoadmapRefusal.StepDescription, is RoadmapRefusal.StepIcon, is RoadmapRefusal.StepLinks,
    -> Refusal.Unfit
    is RoadmapRefusal.StepTaken, is RoadmapRefusal.RoadmapTaken -> Refusal.Other
}
