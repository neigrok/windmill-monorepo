package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.coach.Coach
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.HalfMadeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.LeftViews
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.ListedFolder
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapStore
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedAddress

// Where the roadmaps are kept.
interface RoadmapShelf {
    val limits: Limits

    // None where it could not be read.
    suspend fun list(): ListMoment?

    suspend fun open(roadmap: String): Asked

    // Of one that was opened here, for whoever it was opened by.
    suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords): RoadmapEnd<Unit>

    suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep): RoadmapEnd<Unit>

    suspend fun keepLast(roadmap: String)

    // The roadmaps that were left on their Graph.
    suspend fun onGraph(): Set<String>

    suspend fun leave(roadmap: String, isGraph: Boolean)

    suspend fun address(typed: String): TypedAddress?

    // None where the text holds nothing.
    suspend fun readPlan(text: String): Plan?
}

// The list of the roadmaps as it stood when it was read.
interface ListMoment {
    val listed: List<Listing>
    val folders: List<ListedFolder>
    val first: String?
    val awaits: Awaits?
    val setAside: List<AsideGroup>

    // Two phones have made folders under one name, which are shown as one and wait for `settleFolders`.
    val hasTwins: Boolean

    fun find(words: String): List<Listing>

    fun standing(seen: Folder): Folder?

    fun root(roadmap: String): String?

    fun guide(folder: String): String?

    // Whether the store may tell of them otherwise by now. Any doubt says that it may.
    suspend fun isOutdated(): Boolean

    suspend fun newRoadmapId(): String?

    suspend fun create(roadmap: NewRoadmap): RoadmapEnd<Unit>

    suspend fun deletion(roadmap: String): Ended<Deletion.OfRoadmap>

    suspend fun delete(roadmap: String): RoadmapEnd<Unit>

    suspend fun file(roadmap: String, folder: String?): RoadmapEnd<Unit>

    suspend fun createFolder(name: String, roadmap: String?): RoadmapEnd<Unit>

    suspend fun renameFolder(folder: String, name: String): RoadmapEnd<Unit>

    suspend fun writeGuide(folder: String, words: Typed): RoadmapEnd<Unit>

    suspend fun deletionOfFolder(folder: String): Ended<Deletion.OfFolder>

    suspend fun deleteFolder(folder: String, roadmaps: List<String>): RoadmapEnd<Unit>

    suspend fun settleFolders(): RoadmapEnd<Unit>

    suspend fun discard(changes: Set<String>): RoadmapEnd<Unit>
}

sealed interface Asked {
    data class Read(val moment: RoadmapMoment) : Asked

    data class OnItsWay(val awaits: Awaits) : Asked

    data object Unread : Asked

    data object Gone : Asked
}

// One roadmap as it stood when it was read. After a write another one is read.
interface RoadmapMoment {
    val roadmap: OpenRoadmap

    suspend fun isOutdated(): Boolean

    suspend fun beginStep(named: String, after: String?): HalfMadeStep?

    suspend fun holds(step: String): Boolean

    suspend fun isDone(step: String): Boolean

    // The steps that completing this one unlocks.
    suspend fun unlocks(step: String): Set<String>

    // The first one first.
    suspend fun stepsSince(earlier: RoadmapMoment): List<String>

    // Answers what completing it has unlocked.
    suspend fun mark(step: String, isDone: Boolean): RoadmapEnd<Set<String>>

    suspend fun create(step: NewStep): RoadmapEnd<Unit>

    suspend fun recolour(steps: Set<String>, hue: Hue): RoadmapEnd<Unit>

    suspend fun save(step: String, saved: StepWords, left: StepWords): RoadmapEnd<Unit>

    suspend fun change(step: String, change: StepChange): RoadmapEnd<Unit>

    suspend fun clearLanded(landed: LandedStep): RoadmapEnd<Unit>

    suspend fun deletionOfStep(step: String): Ended<Deletion>

    suspend fun deletionOfSteps(chosen: Chosen): Ended<Deletion>

    suspend fun delete(steps: Set<String>): RoadmapEnd<Unit>

    // The ids that a choice made on a Board stands for.
    suspend fun steps(chosen: Chosen): Set<String>

    suspend fun change(change: RoadmapChange): RoadmapEnd<Unit>

    suspend fun readPlan(text: String): Plan?

    suspend fun add(plan: Plan): RoadmapEnd<List<String>>
}

sealed interface RoadmapEnd<out T> {
    data class Done<T>(val made: T) : RoadmapEnd<T>

    data class Refused(val why: Refusal) : RoadmapEnd<Nothing>

    data object NotWritten : RoadmapEnd<Nothing>

    data object NotKnown : RoadmapEnd<Nothing>
}

// The roadmaps while the app lives. After a change only what it has made old is read anew: a roadmap as its Board asks for it,
// and the list once it is looked at, since that reads every roadmap there is.
class RoadmapKeeper(
    private val shelf: RoadmapShelf,
    override val shared: SharedRoadmaps,
    private val scope: CoroutineScope,
    private val coach: Coach? = null,
    private val sharing: () -> SharingSeat = { SharingSeat() },
) : RoadmapStore {
    private var moment by mutableStateOf<Moment?>(null)

    // Two steps may be ticked off at once, and the second stands on what the first has left.
    private val writing = Mutex()

    // One moment follows from another, and none is lost between two that come at once.
    private val moving = Mutex()
    private val listing = Mutex()
    private var maySettle = true

    // The roadmaps that were left on their Graph, read before the first one is shown.
    private val onGraph = mutableSetOf<String>()
    private val work = RoadmapWork(this, scope)

    // None until the roadmaps are read for the first time.
    val roadmap: Roadmap? by derivedStateOf { moment?.let { Roadmap(it, work, coach, sharing = sharing()) } }

    // They could not be read, and nothing of them is there to show.
    var isShut by mutableStateOf(false)
        private set

    // A person has come to the roadmaps, or asks for them once more. What was read stands until something changes it.
    fun look() {
        if (moment != null) return

        scope.launch { isShut = !readList() }
    }

    // The store has changed, of itself or by what was done here.
    suspend fun readAgain() = moveOn()

    override val limits get() = shelf.limits

    // The shelf is told whenever a person turns to the other view.
    override val views = object : LeftViews {
        override fun isGraph(roadmap: String) = roadmap in onGraph

        override fun leave(roadmap: String, isGraph: Boolean) {
            val isTurned = if (isGraph) onGraph.add(roadmap) else onGraph.remove(roadmap)
            if (isTurned) scope.launch { shelf.leave(roadmap, isGraph) }
        }
    }

    override suspend fun newRoadmapId() = moment?.list?.newRoadmapId()

    override suspend fun beginStep(roadmap: String, named: String, after: String?) = opened(roadmap)?.beginStep(named, after)

    // The Board of the one that is opened comes first, and the list after it.
    override suspend fun remember(roadmap: String) {
        shelf.keepLast(roadmap)
        moment?.asked(roadmap)
        refreshList()
    }

    override suspend fun refreshList() = listing.withLock {
        if (moment?.isListBehind == true) readList()
    }

    override suspend fun mark(roadmap: String, step: String, isDone: Boolean) = write(
        roadmap,
        { it.mark(step, isDone) },
        made = { before, now ->
            when {
                now.isDone(step) != isDone -> null
                isDone -> before.unlocks(step)
                else -> emptySet()
            }
        },
    )

    override suspend fun create(step: NewStep) =
        change(step.roadmap, { it.create(step) }, { it.holds(step.id) })

    override suspend fun recolour(roadmap: String, chosen: Chosen, hue: Hue): Ended<Unit> {
        val steps = opened(roadmap)?.steps(chosen).orEmpty()

        return change(roadmap, { it.recolour(steps, hue) }) { now ->
            val found = now.found(steps)
            found.count == 0 || found.kind?.hue == hue
        }
    }

    override suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords) =
        kept(roadmap) { shelf.keep(roadmap, step, words) }

    override suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep) = kept(roadmap) { shelf.keep(roadmap, step) }

    // Nothing that is shown changes with it, unless the roadmap is gone: then the words are among those that were set aside.
    private suspend fun kept(roadmap: OpenRoadmap, keep: suspend () -> RoadmapEnd<Unit>): Ended<Unit> = writing.withLock {
        val end = keep()
        if (moment?.holds(roadmap.id) != true) readList()

        when (end) {
            is RoadmapEnd.Done -> Ended.Made(Unit)
            is RoadmapEnd.Refused -> Ended.Refused(end.why)
            RoadmapEnd.NotWritten, RoadmapEnd.NotKnown -> Ended.NotWritten
        }
    }

    // The words are kept first: what is not kept any more afterwards has been saved, where no answer says so. Some of a save
    // may be written and some not, so it is read anew however it ends.
    override suspend fun save(roadmap: String, step: String, saved: StepWords, left: StepWords): Ended<StepPage?> {
        val ended = change(
            roadmap,
            { now ->
                when (val kept = shelf.keep(now.roadmap, step, saved.with(left))) {
                    is RoadmapEnd.Done -> now.save(step, saved, left)
                    is RoadmapEnd.Refused, RoadmapEnd.NotWritten -> kept
                    // Without them there is nothing to tell by.
                    RoadmapEnd.NotKnown -> RoadmapEnd.NotWritten
                }
            },
            stands = { now -> now.roadmap.page(step)?.unsaved == left },
        )

        return when (ended) {
            is Ended.Made -> Ended.Made(opened(roadmap)?.roadmap?.page(step))
            is Ended.Refused -> ended.also { moveOn() }
            Ended.NotWritten -> Ended.NotWritten.also { moveOn() }
        }
    }

    override suspend fun change(roadmap: String, step: String, change: StepChange) =
        change(roadmap, { it.change(step, change) }) { now -> now.roadmap.page(step)?.shows(change) == true }

    override suspend fun clearLanded(roadmap: String, landed: LandedStep) =
        change(roadmap, { it.clearLanded(landed) }) { now -> landed !in now.roadmap.landed }

    override suspend fun address(typed: String) = shelf.address(typed)

    override suspend fun deletionOfStep(roadmap: String, step: String) = asked(roadmap) { it.deletionOfStep(step) }

    override suspend fun deletionOfSteps(roadmap: String, chosen: Chosen) = asked(roadmap) { it.deletionOfSteps(chosen) }

    override suspend fun deletionOfRoadmap(roadmap: String) = moment?.list?.deletion(roadmap) ?: Ended.NotWritten

    override suspend fun deletionOfFolder(folder: String) = moment?.list?.deletionOfFolder(folder) ?: Ended.NotWritten

    override suspend fun delete(deletion: Deletion): Ended<Unit> = when (deletion) {
        is Deletion.OfStep -> delete(deletion.roadmap, setOf(deletion.step))
        is Deletion.OfSteps -> delete(deletion.roadmap, opened(deletion.roadmap)?.steps(deletion.chosen).orEmpty())
        is Deletion.OfRoadmap ->
            changeList({ it.delete(deletion.roadmap) }) { now -> now.listed.none { it.id == deletion.roadmap } }
        is Deletion.OfFolder ->
            changeList({ it.deleteFolder(deletion.folder.id, deletion.roadmaps) }) { now -> now.guide(deletion.folder.id) == null }
    }

    private suspend fun delete(roadmap: String, steps: Set<String>) =
        change(roadmap, { it.delete(steps) }, { it.found(steps).count == 0 })

    override suspend fun create(roadmap: NewRoadmap) =
        changeList({ it.create(roadmap) }) { now -> now.listed.any { it.id == roadmap.id } }

    override suspend fun file(roadmap: String, folder: String?) =
        changeList({ it.file(roadmap, folder) }) { now -> now.listed.any { it.id == roadmap && it.folder == folder } }

    override suspend fun createFolder(name: String, roadmap: String?) =
        changeList({ it.createFolder(name, roadmap) }) { now -> now.folders.any { it.folder.name == name.trim() } }

    override suspend fun renameFolder(folder: String, name: String) =
        changeList({ it.renameFolder(folder, name) }) { now -> now.folders.any { it.folder == Folder(folder, name.trim()) } }

    override suspend fun writeGuide(folder: String, words: Typed) =
        changeList({ it.writeGuide(folder, words) }) { now -> now.guide(folder) == words.text }

    // Of the list that the person was shown, whatever was read since.
    override suspend fun discard(from: Roadmaps, changes: Set<String>) =
        changeList({ (from as Moment).list.discard(changes) }) { now -> now.setAside.flatMap { it.changes }.none { it.id in changes } }

    override suspend fun change(roadmap: String, change: RoadmapChange) =
        change(roadmap, { it.change(change) }) { now -> now.shows(change) }

    override suspend fun readPlan(text: String, into: String?) =
        if (into == null) shelf.readPlan(text) else opened(into)?.readPlan(text)

    override suspend fun add(plan: Plan, roadmap: String) =
        write(roadmap, { it.add(plan) }, made = { before, now -> now.stepsSince(before).ifEmpty { null } })

    private suspend fun opened(roadmap: String): RoadmapMoment? = (moment?.asked(roadmap) as? Asked.Read)?.moment

    private suspend fun <T> asked(roadmap: String, ask: suspend (RoadmapMoment) -> Ended<T>): Ended<T> =
        when (val asked = moment?.asked(roadmap)) {
            is Asked.Read -> ask(asked.moment)
            Asked.Gone -> Ended.Refused(Refusal.ChangedElsewhere)
            is Asked.OnItsWay, Asked.Unread, null -> Ended.NotWritten
        }

    private suspend fun change(
        roadmap: String,
        write: suspend (RoadmapMoment) -> RoadmapEnd<Unit>,
        stands: suspend (now: RoadmapMoment) -> Boolean,
    ): Ended<Unit> = write(roadmap, write, made = { _, now -> if (stands(now)) Unit else null })

    // Where it is not known whether it was written, what stands afterwards tells.
    private suspend fun <T : Any> write(
        roadmap: String,
        write: suspend (RoadmapMoment) -> RoadmapEnd<T>,
        made: suspend (before: RoadmapMoment, now: RoadmapMoment) -> T?,
    ): Ended<T> = writing.withLock {
        asked(roadmap) { before ->
            when (val end = write(before)) {
                is RoadmapEnd.Done -> {
                    moveOn()
                    Ended.Made(end.made)
                }
                is RoadmapEnd.Refused -> Ended.Refused(end.why)
                RoadmapEnd.NotWritten -> Ended.NotWritten
                RoadmapEnd.NotKnown -> {
                    moveOn()
                    opened(roadmap)?.let { made(before, it) }?.let { Ended.Made(it) } ?: Ended.NotWritten
                }
            }
        }
    }

    private suspend fun changeList(
        write: suspend (ListMoment) -> RoadmapEnd<Unit>,
        stands: (now: ListMoment) -> Boolean,
    ): Ended<Unit> = writing.withLock {
        val list = moment?.list ?: return Ended.NotWritten

        when (val end = write(list)) {
            is RoadmapEnd.Done -> {
                if (!readList()) moveOn()
                Ended.Made(Unit)
            }
            is RoadmapEnd.Refused -> Ended.Refused(end.why)
            RoadmapEnd.NotWritten -> Ended.NotWritten
            RoadmapEnd.NotKnown -> {
                val stands = readList() && stands(checkNotNull(moment).list)
                if (stands) Ended.Made(Unit) else Ended.NotWritten
            }
        }
    }

    // What a change has made old is not shown after it, and what it has not stands.
    private suspend fun moveOn() = moving.withLock { moment = moment?.moved() }

    private suspend fun readList(): Boolean {
        if (moment == null) onGraph += shelf.onGraph()

        val list = shelf.list()
        moving.withLock {
            if (list == null) moment?.lacks = true else moment = Moment(list, moment?.standing().orEmpty())
        }

        // What was written while it was read may not be in it.
        if (list?.isOutdated() == true) moveOn()
        if (list?.hasTwins == true) settleFolders()
        return list != null
    }

    // Folders of one name become one by themselves, and nobody is told. One try at a time: it reads the list anew, and one
    // that fails would fail again.
    private fun settleFolders() {
        if (!maySettle) return

        maySettle = false
        scope.launch { maySettle = changeList(ListMoment::settleFolders) { !it.hasTwins } is Ended.Made }
    }

    private inner class Moment(
        val list: ListMoment,
        read: Map<String, RoadmapMoment>,
        val isListBehind: Boolean = false,
    ) : Roadmaps {
        private val read = read.toMutableMap()
        private val reading = Mutex()

        // Something was asked for that was not there. Any change may bring it, so after each of them it is asked for again.
        var lacks = false

        override val listed get() = list.listed
        override val folders get() = list.folders
        override val first get() = list.first
        override val awaits get() = list.awaits
        override val setAside get() = list.setAside

        override fun find(words: String) = list.find(words)

        override fun standing(seen: Folder) = list.standing(seen)

        override fun root(roadmap: String) = list.root(roadmap)

        override fun guide(folder: Folder) = list.guide(folder.id)

        override suspend fun open(roadmap: String): Opening = when (val asked = asked(roadmap)) {
            is Asked.Read -> Opening.Read(asked.moment.roadmap)
            is Asked.OnItsWay -> Opening.OnItsWay(asked.awaits)
            Asked.Unread -> Opening.Unread
            Asked.Gone -> {
                // Whoever hears of it turns to the first of the others.
                refreshList()
                Opening.Gone
            }
        }

        suspend fun holds(roadmap: String) = reading.withLock { roadmap in read }

        suspend fun standing(): Map<String, RoadmapMoment> = reading.withLock { read.filterValues { !it.isOutdated() } }

        // This one where all of it stands. What the rest of a list waits for changes with the network too, of which no store
        // tells.
        suspend fun moved(): Moment {
            val standing = standing()
            val isListBehind = isListBehind || list.awaits != null || list.isOutdated()
            val stands = standing.size == read.size && isListBehind == this.isListBehind && !lacks

            return if (stands) this else Moment(list, standing, isListBehind)
        }

        // Each roadmap is read once, however often its Board is asked something else.
        suspend fun asked(roadmap: String): Asked = reading.withLock {
            read[roadmap]?.let { return Asked.Read(it) }

            shelf.open(roadmap).also { if (it is Asked.Read) read[roadmap] = it.moment else lacks = true }
        }
    }
}

// Whether a change has come to be, for one whose answer was lost.
private suspend fun RoadmapMoment.shows(change: RoadmapChange): Boolean {
    if (change is RoadmapChange.Rename) return roadmap.title == change.title.trim()
    val about = roadmap.about() ?: return false

    return when (change) {
        is RoadmapChange.Rename -> true
        is RoadmapChange.File -> about.folder == change.folder
        is RoadmapChange.Share -> (roadmap.sharing?.link != null) == change.isPublic
        is RoadmapChange.WriteGuide -> about.guide == change.words.text
        is RoadmapChange.MakeKind -> about.wearer(change.hue)?.id != null
        is RoadmapChange.NameKind -> about.kind(change.kind)?.kind?.name.orEmpty() == change.name.trim()
        is RoadmapChange.DescribeKind -> about.kind(change.kind)?.description == change.description.trim()
        is RoadmapChange.RecolourKind -> about.kind(change.kind.copy(hue = change.hue))?.kind?.hue == change.hue
        is RoadmapChange.DeleteKind -> about.kinds.none { it.id == change.id }
    }
}

private suspend fun RoadmapMoment.found(steps: Set<String>) = roadmap.board(BoardQuery()).chosen(Choice(steps))
