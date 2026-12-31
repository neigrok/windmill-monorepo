package works.windmill.app

import java.time.Instant
import java.util.TimeZone
import works.windmill.core.ActivityDay as StoredDay
import works.windmill.core.ActivityDayName
import works.windmill.core.AsideDeed as StoredDeed
import works.windmill.core.AsideGroup as StoredAside
import works.windmill.core.AsideReason as StoredReason
import works.windmill.core.AskedRoadmap
import works.windmill.core.Awaits as StoredAwaits
import works.windmill.core.BesideChange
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
import works.windmill.core.KindWearers
import works.windmill.core.LandedStep as StoredLanded
import works.windmill.core.LandingStep
import works.windmill.core.LaneName
import works.windmill.core.LeadsBack
import works.windmill.core.LinkChange
import works.windmill.core.LinkedSide as StoredSide
import works.windmill.core.LinkedStep as StoredLinked
import works.windmill.core.ListedFolder as StoredFolder
import works.windmill.core.ListedRoadmap
import works.windmill.core.Meeting as StoredMeeting
import works.windmill.core.NewLink as StoredNewLink
import works.windmill.core.NewStep as StoredNewStep
import works.windmill.core.OpenedRoadmap as StoredOpening
import works.windmill.core.OpenedRoadmapState
import works.windmill.core.OutdatedRead
import works.windmill.core.OwnersProgress
import works.windmill.core.PlanCounts
import works.windmill.core.RoadmapAnswer
import works.windmill.core.RoadmapCounts
import works.windmill.core.RoadmapDetails as StoredDetails
import works.windmill.core.RoadmapEnd as StoredEnd
import works.windmill.core.RoadmapHue
import works.windmill.core.RoadmapMade
import works.windmill.core.RoadmapOpeners
import works.windmill.core.RoadmapRead
import works.windmill.core.RoadmapRefusal
import works.windmill.core.StepKind
import works.windmill.core.StepLosses
import works.windmill.core.StepMark
import works.windmill.core.StepMoment as StoredMoment
import works.windmill.core.TypedKind
import works.windmill.core.TypedStep
import works.windmill.core.readPlan as readText
import works.windmill.core.roadmapLimits
import works.windmill.core.typedAddress as readAddress
import works.windmill.journal.wellFormed
import works.windmill.roadmap.kept.ActivityDay
import works.windmill.roadmap.kept.AsideChange
import works.windmill.roadmap.kept.AsideDeed
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.AsideReason
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Belongings
import works.windmill.roadmap.kept.Board
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.DayName
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Excerpt
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.GuideAbove
import works.windmill.roadmap.kept.HalfMadeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.KindKey
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.Landing
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.LinkedSide
import works.windmill.roadmap.kept.LinkedStep
import works.windmill.roadmap.kept.ListedFolder
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.Meeting
import works.windmill.roadmap.kept.NewLink
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Openable
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Openers
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapFile
import works.windmill.roadmap.kept.Rows
import works.windmill.roadmap.kept.Sharing
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepChoices
import works.windmill.roadmap.kept.StepMoment
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Steps
import works.windmill.roadmap.kept.Subtree
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedAddress
import works.windmill.roadmap.kept.Unlocks

// The roadmaps in the phone's store.
class StoredRoadmap(private val phone: PhoneDevice) : RoadmapShelf {
    private val lane = phone.lane(LaneName.ROADMAP)

    // A map is laid out, and its names placed as it moves, while the other lane writes.
    private val mapLane = phone.Lane()

    override val limits by lazy {
        val limits = roadmapLimits()
        Limits(
            stepTitle = limits.stepNameLength.toInt(),
            description = limits.descriptionLength.toInt(),
            roadmapTitle = limits.nameLength.toInt(),
            note = limits.noteLength.toInt(),
            subtask = limits.subtaskLength.toInt(),
            linkTitle = limits.linkTitleLength.toInt(),
            guide = limits.guideLength.toInt(),
            kindName = limits.kindNameLength.toInt(),
            kindDescription = limits.kindDescriptionLength.toInt(),
            folderName = limits.folderNameLength.toInt(),
        )
    }

    override suspend fun list(): ListMoment? {
        val read = lane.ask(Device::roadmaps)
        phone.tell(read.turn)
        val held = read.roadmaps ?: return null

        val first = lane.ask { it.firstRoadmap(held) }
        phone.tell(first.turn)

        val listed = lane.ask { held.listed(words = "") }.map(::shownListing)
        val folders = lane.ask { held.folders() }.map(::shownFolder)
        val setAside = lane.ask { held.setAside() }.map(::shownAside)
        return ReadList(held, listed, folders, first.id, setAside, lane.ask { held.hasTwinsToSettle() })
    }

    override suspend fun open(roadmap: String): Asked = asked { it.openRoadmap(roadmap) }

    // Somebody else's, as whoever has its link sees it.
    suspend fun openShared(roadmap: String, progress: OwnersProgress?): Opening = when (val asked = asked { it.sharedRoadmap(roadmap, progress) }) {
        is Asked.Read -> Opening.Read(asked.moment.roadmap)
        is Asked.OnItsWay -> Opening.OnItsWay(asked.awaits)
        Asked.Unread -> Opening.Unread
        Asked.Gone -> Opening.Gone
    }

    private suspend fun asked(ask: (Device) -> RoadmapRead): Asked {
        val (asked, turn) = lane.ask { device ->
            val read = ask(device)
            val asked = when (val stands = read.roadmap) {
                is AskedRoadmap.Open -> Asked.Read(ReadRoadmap(stands.roadmap))
                AskedRoadmap.Missing -> Asked.Gone
                is AskedRoadmap.OnItsWay -> Asked.OnItsWay(shownAwaits(stands.awaits))
                AskedRoadmap.NotRead -> Asked.Unread
            }
            asked to read.turn
        }
        phone.tell(turn)

        return asked
    }

    override suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords) =
        done { it.keepStepDraft((roadmap as Opened).held, step, storedWords(words)) }

    override suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep) =
        done { it.keepNewStep((roadmap as Opened).held, typedStep(step.step, step.line)) }

    override suspend fun keepLast(roadmap: String) = phone.tell(lane.ask { it.keepLastRoadmap(roadmap) })

    override suspend fun onGraph(): Set<String> {
        val read = lane.ask(Device::roadmapsOnGraph)
        phone.tell(read.turn)

        return read.ids.toSet()
    }

    override suspend fun leave(roadmap: String, isGraph: Boolean) =
        phone.tell(lane.ask { it.keepRoadmapOnGraph(roadmap, isGraph) })

    override suspend fun readPlan(text: String): Plan? {
        if (text.isBlank()) return null

        return lane.ask { StoredPlan(readText(wellFormed(text))) }
    }

    override suspend fun address(typed: String): TypedAddress? =
        lane.ask { readAddress(wellFormed(typed))?.let { TypedAddress(it.address, it.isWhole) } }

    private suspend fun isOutdated(ask: (Device) -> OutdatedRead): Boolean {
        val read = lane.ask(ask)
        phone.tell(read.turn)

        return read.isOutdated
    }

    private inner class ReadList(
        private val held: HeldRoadmaps,
        override val listed: List<Listing>,
        override val folders: List<ListedFolder>,
        override val first: String?,
        override val setAside: List<AsideGroup>,
        override val hasTwins: Boolean,
    ) : ListMoment {
        override val awaits = held.awaits()?.let(::shownAwaits)

        override fun find(words: String) = held.listed(wellFormed(words)).map(::shownListing)

        override fun standing(seen: Folder) = held.standingFolder(seen.id, seen.name)?.let(::shownFolder)?.folder

        override fun root(roadmap: String) = held.root(roadmap)

        override fun guide(folder: String) = held.folderGuide(folder)

        override suspend fun isOutdated() = isOutdated { it.areRoadmapsOutdated(held) }

        override suspend fun newRoadmapId() = minted { it.mintRoadmapId(held) }

        // An empty plan is of the one step that has the roadmap's name.
        override suspend fun create(roadmap: NewRoadmap): RoadmapEnd<Unit> = done { device ->
            val plan = (roadmap.plan as StoredPlan?)?.held ?: readText("")
            device.createRoadmap(held, roadmap.id, plan, wellFormed(roadmap.title), roadmap.folder)
        }

        override suspend fun deletion(roadmap: String): Ended<Deletion.OfRoadmap> {
            val listing = listed.find { it.id == roadmap } ?: return Ended.Refused(Refusal.ChangedElsewhere)
            val read = lane.ask { it.roadmapLosses(roadmap) }
            phone.tell(read.turn)
            val losses = read.losses ?: return Ended.NotWritten

            return Ended.Made(Deletion.OfRoadmap(roadmap, listing.title, shownOpeners(losses.openers), losses.losesWords))
        }

        override suspend fun delete(roadmap: String) = done { it.deleteRoadmap(held, roadmap) }

        override suspend fun file(roadmap: String, folder: String?) = done { it.fileRoadmap(held, roadmap, folder) }

        override suspend fun createFolder(name: String, roadmap: String?) = done { it.createFolder(held, wellFormed(name), roadmap) }

        override suspend fun renameFolder(folder: String, name: String) = done { it.renameFolder(held, folder, wellFormed(name)) }

        override suspend fun writeGuide(folder: String, words: Typed) = done { it.writeFolderGuide(held, folder, storedTyped(words)) }

        override suspend fun deletionOfFolder(folder: String): Ended<Deletion.OfFolder> {
            val listed = folders.find { it.folder.id == folder } ?: return Ended.Refused(Refusal.FolderGone)
            val read = lane.ask { it.folderLosses(held, folder) }
            phone.tell(read.turn)
            val losses = read.losses ?: return Ended.NotWritten

            val openers = losses.withRoadmaps.openers?.steps?.toInt()
            val deletion = Deletion.OfFolder(listed.folder, losses.roadmaps, losses.hasGuide, openers, losses.withRoadmaps.losesWords)
            return Ended.Made(deletion)
        }

        override suspend fun deleteFolder(folder: String, roadmaps: List<String>) = done { it.deleteFolder(held, folder, roadmaps) }

        override suspend fun settleFolders() = done { it.settleFolders(held) }

        override suspend fun discard(changes: Set<String>) = done { it.discardSetAside(held, changes.toList()) }
    }

    private inner class ReadRoadmap(val held: HeldRoadmap) : RoadmapMoment {
        override val roadmap = Opened(held)

        override suspend fun isOutdated() = isOutdated { it.isRoadmapOutdated(held) }

        override suspend fun beginStep(named: String, after: String?): HalfMadeStep? {
            val begun = lane.ask { it.beginStep(held, wellFormed(named), after) }
            phone.tell(begun.turn)

            return begun.step?.let { shownHalfMade(it, roadmap.id) }
        }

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

        override suspend fun create(step: NewStep) = done { it.createStep(held, typedStep(step, line = "")) }

        override suspend fun recolour(steps: Set<String>, hue: Hue) = done { it.recolorSteps(held, steps.toList(), storedHue(hue)) }

        override suspend fun save(step: String, saved: StepWords, left: StepWords) =
            done { it.saveStep(held, step, storedWords(saved), storedWords(left)) }

        override suspend fun change(step: String, change: StepChange) = done { stored(change, step, it) }

        override suspend fun clearLanded(landed: LandedStep): RoadmapEnd<Unit> {
            val linkedFrom = when (val meeting = landed.meeting) {
                is Meeting.Follows -> meeting.linkedFrom
                Meeting.CameBack -> emptyList()
            }

            return done { it.clearLanded(held, landed.step, linkedFrom) }
        }

        private fun stored(change: StepChange, step: String, device: Device): RoadmapAnswer = when (change) {
            is StepChange.Rename -> device.renameStep(held, step, wellFormed(change.title))
            is StepChange.Recolour -> device.recolorSteps(held, listOf(step), storedHue(change.hue))
            StepChange.DeleteNote -> device.changeBeside(held, step, BesideChange.DeleteNote)
            is StepChange.TickSubtask -> device.changeBeside(held, step, BesideChange.TickSubtask(change.id, change.isDone))
            is StepChange.DeleteSubtask -> device.changeBeside(held, step, BesideChange.DeleteSubtask(change.id))
            is StepChange.DeleteOwnLink -> device.changeBeside(held, step, BesideChange.DeleteLink(change.id))
            is StepChange.AddLink ->
                device.changeLinks(held, step, LinkChange.Add(wellFormed(change.address), wellFormed(change.title)))
            is StepChange.RetitleLink ->
                device.changeLinks(held, step, LinkChange.Retitle(change.link.url, change.link.title, wellFormed(change.title)))
            is StepChange.DeleteLink -> device.changeLinks(held, step, LinkChange.Drop(change.link.url, change.link.title))
            is StepChange.Require -> device.linkSteps(held, from = change.step, to = step, change.isLinked)
            is StepChange.Open -> device.linkSteps(held, from = step, to = change.step, change.isLinked)
            is StepChange.OpenRoadmap -> device.pointStep(held, step, change.roadmap)
        }

        override suspend fun deletionOfStep(step: String): Ended<Deletion> = losses(listOf(step)) { losses ->
            val owned = losses.owned.firstOrNull()?.let { roadmap -> Subtree(roadmap.steps?.toInt()) }
            val own = Belongings(owned, hasNote = losses.notes > 0u, losses.subtasks.toInt(), losses.links.toInt())
            val title = held.step(step)?.name?.ifBlank { null }

            Deletion.OfStep(roadmap.id, step, title, own, shownOpeners(losses.openers), losses.losesWords)
        }

        override suspend fun deletionOfSteps(chosen: Chosen): Ended<Deletion> {
            val steps = steps(chosen).toList()
            if (steps.size == 1) return deletionOfStep(steps.single())

            return losses(steps) { losses ->
                val owned = losses.owned.singleOrNull()?.title?.ifBlank { null }
                Deletion.OfSteps(roadmap.id, chosen, losses.owned.size, owned, losses.losesWords)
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

        override suspend fun change(change: RoadmapChange) = done { stored(change, it) }

        private fun stored(change: RoadmapChange, device: Device): RoadmapAnswer = when (change) {
            is RoadmapChange.Rename -> device.renameRoadmap(held, wellFormed(change.title))
            is RoadmapChange.File -> device.fileOpenRoadmap(held, change.folder)
            is RoadmapChange.Share -> device.shareRoadmap(held, change.isPublic)
            is RoadmapChange.WriteGuide -> device.writeGuide(held, storedTyped(change.words))
            is RoadmapChange.MakeKind -> device.createKind(held, storedHue(change.hue), TypedKind(name = null, description = null))
            is RoadmapChange.NameKind -> stored(change.kind, TypedKind(wellFormed(change.name), description = null), device)
            is RoadmapChange.DescribeKind -> stored(change.kind, TypedKind(name = null, wellFormed(change.description)), device)
            is RoadmapChange.RecolourKind -> {
                val wearers = change.kind.id?.let(KindWearers::Kind) ?: KindWearers.Hue(storedHue(change.kind.hue))
                device.recolorKind(held, wearers, storedHue(change.hue))
            }
            is RoadmapChange.DeleteKind -> device.deleteKind(held, change.id)
        }

        private fun stored(kind: KindKey, words: TypedKind, device: Device): RoadmapAnswer {
            val id = kind.id ?: return device.nameHue(held, storedHue(kind.hue), words)
            return device.changeKind(held, id, words)
        }

        override suspend fun readPlan(text: String): Plan? = lane.ask { held.readPasted(wellFormed(text))?.let(::StoredPaste) }

        override suspend fun add(plan: Plan) = end(lane.ask { it.pasteSteps(held, (plan as StoredPaste).held) }) { made ->
            when (made) {
                is RoadmapMade.Steps -> made.ids
                is RoadmapMade.Roadmap, is RoadmapMade.Kind, is RoadmapMade.Folder, RoadmapMade.Nothing -> emptyList()
            }
        }
    }

    private suspend fun minted(mint: (Device) -> RoadmapAnswer): String? {
        val end = end(lane.ask(mint)) { made ->
            when (made) {
                is RoadmapMade.Roadmap -> made.id
                is RoadmapMade.Steps, is RoadmapMade.Kind, is RoadmapMade.Folder, RoadmapMade.Nothing -> null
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
    private inner class Opened(val held: HeldRoadmap) : OpenRoadmap {
        private val head = held.head()

        override val id = head.id
        override val title = head.title.ifBlank { null }
        override val counts = shownCounts(head.counts)
        override val isSubtree = head.isSubtree
        override val takesSteps = head.takesSteps
        override val kinds = held.kinds().map(::shownKind)
        override val kindsInUse = held.filters().map(::shownKind)
        override val sharing = held.sharing()?.let { Sharing(it.link, it.isHeard, it.hasSubtrees) }
        override val landed = held.landed().map(::shownLanded)

        private val kindByHue = kinds.associateBy(Kind::hue)

        override suspend fun board(query: BoardQuery) = lane.ask { StoredBoard(held.board(storedQuery(query)), kindByHue) }

        override suspend fun page(step: String) = lane.ask { held.stepPage(step)?.let { shownPage(it, kindByHue).copy(link = held.stepLink(step)) } }

        override suspend fun page(step: NewStep): StepPage? {
            val read = lane.ask { it.newStepPage(held, storedStep(step)) }
            phone.tell(read.turn)

            return read.page?.let { shownPage(it, kindByHue) }
        }

        override suspend fun activity(step: String?): List<ActivityDay>? {
            val read = lane.ask { it.roadmapActivity(held, step, TimeZone.getDefault().id) }
            phone.tell(read.turn)

            return read.days?.map(::shownDay)
        }

        override suspend fun about() = lane.ask { held.details()?.let(::shownAbout) }

        override suspend fun exported(shownName: String) =
            lane.ask { held.exported(wellFormed(shownName))?.let { RoadmapFile(it.name, it.text) } }

        override suspend fun names() = lane.ask { held.names().reversed().associate { it.name to it.id } }

        override suspend fun choices(step: LinkedStep, side: LinkedSide, words: String, leading: List<String>): StepChoices? {
            val stored = when (side) {
                LinkedSide.Requires -> StoredSide.REQUIRES
                LinkedSide.Opens -> StoredSide.OPENS
            }

            val linked = when (step) {
                is LinkedStep.Standing -> StoredLinked.Standing(step.step)
                is LinkedStep.New -> StoredLinked.New(storedStep(step.step))
            }

            return lane.ask { held.choices(linked, stored, wellFormed(words), leading)?.let { StoredChoices(it, kindByHue) } }
        }

        override suspend fun graph(earlier: Graph?): Graph? {
            val last = earlier as StoredGraph?
            val (graph, turn) = mapLane.ask { device ->
                val read = device.roadmapGraph(held, last?.held)
                read.graph?.let { StoredGraph(it, kindByHue, StoredMap(it.picture(), mapLane, last?.map)) } to read.turn
            }
            phone.tell(turn)

            return graph
        }

        override suspend fun openable(): Openable? {
            val read = lane.ask { it.openableRoadmaps(held) }
            phone.tell(read.turn)

            return read.roadmaps?.let { StoredOpenable(it, lane) }
        }

        override suspend fun landing(requires: List<String>): Landing {
            val landing = lane.ask { held.landing(requires) }
            return Landing(shownState(landing.column), landing.waits.size, landing.waits.singleOrNull()?.ifBlank { null })
        }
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

    override fun named(title: String) = StoredPlan(held, wellFormed(title))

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
    words = wellFormed(query.words),
    branch = query.branch,
    isDoneExpanded = query.isDoneUnfolded,
    revealed = query.revealed,
)

private fun shownAside(held: StoredAside) =
    AsideGroup(held.roadmap, shownReason(held.reason), held.changes.map { AsideChange(it.id, it.title, shownDeed(it.deed), it.words) })

internal fun shownReason(reason: StoredReason) = when (reason) {
    StoredReason.ROADMAP_DELETED -> AsideReason.RoadmapDeleted
    StoredReason.ROADMAP_FULL -> AsideReason.RoadmapFull
    StoredReason.ACCESS_ENDED -> AsideReason.AccessEnded
    StoredReason.NOTE_TOO_LONG -> AsideReason.NoteTooLong
    StoredReason.STEP_DELETED -> AsideReason.StepDeleted
}

internal fun shownDeed(deed: StoredDeed) = when (deed) {
    StoredDeed.NEW_STEP -> AsideDeed.NewStep
    StoredDeed.STEP_EDITED -> AsideDeed.StepEdited
    StoredDeed.NEW_KIND -> AsideDeed.NewKind
    StoredDeed.KIND_EDITED -> AsideDeed.KindEdited
    StoredDeed.ROADMAP_RENAMED -> AsideDeed.RoadmapRenamed
    StoredDeed.GUIDE_EDITED -> AsideDeed.GuideEdited
    StoredDeed.NEW_SUBTASK -> AsideDeed.NewSubtask
    StoredDeed.SUBTASK_EDITED -> AsideDeed.SubtaskEdited
    StoredDeed.NEW_LINK -> AsideDeed.NewLink
    StoredDeed.LINK_EDITED -> AsideDeed.LinkEdited
    StoredDeed.NOTE_EDITED -> AsideDeed.NoteEdited
}

private fun shownListing(held: ListedRoadmap) =
    Listing(held.id, held.title?.ifBlank { null }, held.counts?.let(::shownCounts), held.isOnItsWay, held.folder)

private fun shownFolder(held: StoredFolder) = ListedFolder(Folder(held.id, held.name), held.roadmaps.toInt())

internal fun shownAwaits(awaits: StoredAwaits): Awaits = when (awaits) {
    StoredAwaits.ANSWERS -> Awaits.Answers
    StoredAwaits.NETWORK -> Awaits.Network
    StoredAwaits.SIGN_IN -> Awaits.SignIn
    StoredAwaits.UPDATE -> Awaits.Update
}

internal fun shownCounts(held: RoadmapCounts) = Counts(held.done.toInt(), held.total.toInt())

internal fun shownDayName(name: ActivityDayName) = when (name) {
    ActivityDayName.TODAY -> DayName.Today
    ActivityDayName.YESTERDAY -> DayName.Yesterday
    ActivityDayName.EARLIER -> DayName.Earlier
}

private fun shownDay(held: StoredDay) = ActivityDay(
    name = shownDayName(held.name),
    rows = held.rows.map { it.map(::shownMoment) },
)

private fun shownMoment(held: StoredMoment) =
    StepMoment(held.step, held.name.ifBlank { null }, shownHue(held.hue), held.isCompletion, Instant.ofEpochMilli(held.atMs.toLong()))

private fun shownAbout(held: StoredDetails) = RoadmapAbout(
    isOwned = held.isOwnedByStep,
    guide = held.guide,
    above = held.guidesAbove.map { GuideAbove(it.title.ifBlank { null }, it.text) },
    kinds = held.kinds.map {
        val kind = Kind(shownHue(it.hue), it.name.ifBlank { null })
        LegendKind(it.id, kind, it.description, it.steps.toInt(), it.isRemovable)
    },
    nextHue = held.nextHue?.let(::shownHue),
    folders = held.folders.map { Folder(it.id, it.name) },
    folder = held.folder,
)

private fun shownLanded(held: StoredLanded): LandedStep {
    val meeting = when (val meeting = held.meeting) {
        is StoredMeeting.Follows -> Meeting.Follows(
            meeting.linkedFrom,
            removed = meeting.removed.map { it.ifBlank { null } },
            followed = meeting.followed.map { it.ifBlank { null } },
            meeting.madeAt?.let { Instant.ofEpochMilli(it.toLong()) },
        )
        StoredMeeting.CameBack -> Meeting.CameBack
    }

    return LandedStep(held.step, held.name.ifBlank { null }, meeting)
}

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
        OpenedRoadmapState.ON_ITS_WAY -> OpenedState.OnItsWay
        OpenedRoadmapState.NOT_KNOWN, OpenedRoadmapState.GONE -> OpenedState.Missing
    }
    val counts = held.counts?.takeIf { state == OpenedState.Readable }

    return OpenedRoadmap(
        held.id,
        held.title?.ifBlank { null },
        counts?.let(::shownCounts),
        state,
        held.isOwned,
        held.home?.ifBlank { null },
        held.hasNamesake,
    )
}

// None where no step opens it, and where it cannot be told while a roadmap is still on its way.
private fun shownOpeners(held: RoadmapOpeners?): Openers? {
    if (held == null || held.steps == 0u) return null
    val named = held.roadmaps.take(2).mapNotNull { it?.ifBlank { null } }

    return Openers(held.steps.toInt(), held.roadmaps.size, named, held.opensUnder)
}

internal fun shownState(column: BoardColumnName): StepState = when (column) {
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

private fun shownHalfMade(typed: TypedStep, roadmap: String): HalfMadeStep {
    val links = typed.step.links.map { NewLink(it.url, it.title) }
    val step = NewStep(
        typed.step.id,
        roadmap,
        typed.name,
        typed.description,
        typed.step.hue?.let(::shownHue),
        typed.step.requires,
        typed.step.opens,
        typed.step.roadmap,
        links,
    )

    return HalfMadeStep(step, typed.line)
}

private fun typedStep(step: NewStep, line: String) =
    TypedStep(storedStep(step), wellFormed(step.title), wellFormed(step.description), wellFormed(line))

private fun storedStep(step: NewStep) = StoredNewStep(
    step.id,
    step.hue?.let(::storedHue),
    step.requires,
    step.opens,
    step.opened,
    step.links.map { StoredNewLink(it.url, wellFormed(it.title)) },
)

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
    is RoadmapRefusal.StepGone, is RoadmapRefusal.KindGone, is RoadmapRefusal.KindWorn, is RoadmapRefusal.OpensRoadmap,
    RoadmapRefusal.OwnedByStep, is RoadmapRefusal.HueWorn,
    is RoadmapRefusal.ClosesLoop, RoadmapRefusal.LinksFull, is RoadmapRefusal.RoadmapGone,
    -> Refusal.ChangedElsewhere
    is RoadmapRefusal.LeadsBack -> when (refusal.reason) {
        LeadsBack.THIS -> Refusal.IsThisRoadmap
        LeadsBack.HOLDS -> Refusal.HoldsThisRoadmap
        LeadsBack.OPENS -> Refusal.OpensThisRoadmap
    }
    is RoadmapRefusal.Overtaken -> Refusal.Overtaken
    is RoadmapRefusal.FolderNameTaken -> Refusal.FolderNameTaken(refusal.holder)
    is RoadmapRefusal.FolderGone -> Refusal.FolderGone
    RoadmapRefusal.FoldersFull -> Refusal.FullOfFolders
    RoadmapRefusal.Loop, is RoadmapRefusal.Name, is RoadmapRefusal.Guide, is RoadmapRefusal.KindText, is RoadmapRefusal.StepName,
    is RoadmapRefusal.StepDescription, is RoadmapRefusal.StepIcon, is RoadmapRefusal.StepLinks,
    is RoadmapRefusal.PageText, RoadmapRefusal.NoAddress,
    -> Refusal.Unfit
    is RoadmapRefusal.StepTaken, is RoadmapRefusal.RoadmapTaken, is RoadmapRefusal.FolderName -> Refusal.Other
}
