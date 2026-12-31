package works.windmill.roadmap.kept

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset.UTC
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import works.windmill.design.over.ReportTrouble

// A step that waits for those of `after`.
data class FakeStep(
    val id: String,
    val title: String? = id,
    val description: String = "",
    val hue: Hue = Hue.Terracotta,
    val after: Set<String> = emptySet(),
    val doneAt: Instant? = null,
    val opens: OpenedRoadmap? = null,
    val addedAt: Instant? = null,
    val links: List<StepLink> = emptyList(),
    val beside: Beside = Beside(),
    // How many steps its own Done mark would unlock, which the roadmap that it opens sets aside.
    val setAside: Int? = null,
    // Where it stands on the Graph, across and down, and where its name does.
    val seat: Pair<Float, Float>? = null,
    val nameAt: NameSide = NameSide.Below,
)

data class FakeRoadmap(
    val id: String,
    val title: String?,
    val steps: List<FakeStep>,
    val isRead: Boolean = true,
    // What it waits for, where it is still on its way.
    val awaits: Awaits? = null,
    val about: RoadmapAbout = RoadmapAbout(),
    // The roadmap that it stands in, which stands before it among all of them.
    val under: String? = null,
    // The id of the folder that it is in.
    val folder: String? = null,
    val sharing: Sharing = Sharing(),
    // What a sync has landed that the person has yet to be told of.
    val landed: List<LandedStep> = emptyList(),
)

data class FakeFolder(val id: String, val name: String, val guide: String = "")

data class FakePlan(
    override val title: String?,
    val planned: List<PlannedStep>,
    override val branches: Int = 0,
    override val done: Int = 0,
    override val notes: Int = 0,
) : Plan {
    override val steps = Listed(planned)

    override fun named(title: String) = this
}

class Listed<T>(private val items: List<T>, private val onAsked: () -> Unit = {}) : Rows<T> {
    override val count get() = items.size

    override fun window(first: Int, size: Int): List<T> {
        onAsked()
        return items.drop(first).take(size)
    }
}

// All that stands at one time.
data class FakeKept(
    val roadmaps: List<FakeRoadmap>,
    val folders: List<FakeFolder>,
    val setAside: List<AsideGroup>,
    val awaits: Awaits?,
)

// Roadmaps in memory. Whatever changes them gives the room a new moment, whose list tells of that only once it is asked for, as
// on a phone.
class RoadmapFake(
    roadmaps: List<FakeRoadmap>,
    setAside: List<AsideGroup> = emptyList(),
    awaits: Awaits? = null,
    folders: List<FakeFolder> = emptyList(),
) : RoadmapStore {
    var moment by mutableStateOf(FakeKept(roadmaps, folders, setAside, awaits).let { Moment(it, listedFrom = it) })
        private set

    // How many windows of rows the room has asked for.
    var windows = 0

    // What the next acts come to, where it is not that they are done.
    var refusal: Refusal? = null
    var writes = true

    // An act waits for this, so that a test can look at the room meanwhile.
    var held: CompletableDeferred<Unit>? = null

    val remembered = mutableListOf<String>()

    // How often the list was read since the room was opened.
    var listings = 0
    val plans = mutableMapOf<String, FakePlan>()
    val deletions = mutableMapOf<String, Deletion>()

    // The steps elsewhere that open what is in a folder.
    var openersElsewhere = 0

    // What the person was told of.
    val cleared = mutableListOf<LandedStep>()

    // What is kept of the pages of steps, as a device keeps it whether the app lives or not.
    val drafts = mutableMapOf<String, StepWords>()

    // The step that was left half made in each roadmap.
    val halfMade = mutableMapOf<String, HalfMadeStep>()

    private var made = 0
    private val now = Instant.parse("2030-01-31T12:00:00Z")

    override val limits = Limits(stepTitle = 60, description = 200, roadmapTitle = 40, note = 300, subtask = 60, linkTitle = 60, guide = 1_000, kindName = 24, kindDescription = 80, folderName = 40)

    override val shared = Shared()

    // The roadmaps that were left on their Graph.
    val onGraph = mutableSetOf<String>()

    override val views = object : LeftViews {
        override fun isGraph(roadmap: String) = roadmap in onGraph

        override fun leave(roadmap: String, isGraph: Boolean) {
            if (isGraph) onGraph += roadmap else onGraph -= roadmap
        }
    }

    override suspend fun newRoadmapId() = "roadmap ${++made}"

    override suspend fun beginStep(roadmap: String, named: String, after: String?): HalfMadeStep {
        val begun = halfMade[roadmap] ?: HalfMadeStep(NewStep("step ${++made}", roadmap))
        val requires = (begun.step.requires + listOfNotNull(after)).distinct()

        return begun.copy(step = begun.step.copy(title = begun.step.title.ifBlank { named }, requires = requires))
    }

    override suspend fun remember(roadmap: String) {
        remembered += roadmap
    }

    override suspend fun refreshList() = readList()

    private fun readList() {
        if (moment.listedFrom === moment.kept) return

        listings++
        moment = Moment(moment.kept, listedFrom = moment.kept)
    }

    private fun move(kept: FakeKept) {
        moment = Moment(kept, moment.listedFrom)
    }

    // What another device has done, which a sync brings.
    fun change(roadmap: String, change: (List<FakeStep>) -> List<FakeStep>) {
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.copy(steps = change(it.steps)) else it } }
    }

    fun change(change: (List<FakeRoadmap>) -> List<FakeRoadmap>) {
        move(moment.kept.copy(roadmaps = change(moment.roadmaps)))
    }

    // What a sync has just landed in a roadmap.
    fun land(roadmap: String, vararg landed: LandedStep) {
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.copy(landed = it.landed + landed) else it } }
    }

    // What the rest of the list waits for now.
    fun wait(awaits: Awaits?) {
        move(moment.kept.copy(awaits = awaits))
    }

    // What a sync has set aside since.
    fun setAside(groups: List<AsideGroup>) {
        move(moment.kept.copy(setAside = groups))
    }

    // Roadmaps in a folder that is not among them any more are in none.
    fun changeFolders(change: (List<FakeFolder>) -> List<FakeFolder>) {
        val folders = change(moment.kept.folders)
        val roadmaps = moment.roadmaps.map { roadmap -> roadmap.copy(folder = roadmap.folder?.takeIf { id -> folders.any { it.id == id } }) }
        move(moment.kept.copy(roadmaps = roadmaps, folders = folders))
    }

    // What was discarded, by the changes that the list it was discarded from showed.
    val discarded = mutableListOf<AsideChange>()

    override suspend fun discard(from: Roadmaps, changes: Set<String>) = act {
        discarded += from.setAside.flatMap { it.changes }.filter { it.id in changes }
        val left = moment.kept.setAside.map { group -> group.copy(changes = group.changes.filter { it !in discarded }) }
        setAside(left.filter { it.changes.isNotEmpty() })
        readList()
    }

    fun steps(roadmap: String) = moment.roadmaps.single { it.id == roadmap }.steps

    private suspend fun <T> act(write: () -> T): Ended<T> {
        held?.await()
        refusal?.let { return Ended.Refused(it) }
        return if (writes) Ended.Made(write()) else Ended.NotWritten
    }

    override suspend fun mark(roadmap: String, step: String, isDone: Boolean) = act {
        val before = open(roadmap).locked.map { it.id }
        change(roadmap) { steps -> steps.map { if (it.id == step) it.copy(doneAt = now.takeIf { isDone }) else it } }
        before.toSet() - open(roadmap).locked.map { it.id }.toSet()
    }

    override suspend fun create(step: NewStep) = act {
        change(step.roadmap) { steps ->
            if (steps.any { it.id == step.id }) return@change steps
            steps.map { if (it.id in step.opens) it.copy(after = it.after + step.id) else it } + made(step)
        }
        halfMade -= step.roadmap
    }

    // As the store has it, whether it was made already or not.
    private fun made(step: NewStep) = FakeStep(
        step.id,
        step.title,
        step.description,
        step.hue ?: Hue.Sky,
        step.requires.toSet(),
        opens = step.opened?.let(::opened),
        links = step.links.map { link(it.url, it.title) },
    )

    override suspend fun recolour(roadmap: String, chosen: Chosen, hue: Hue) = act {
        val steps = (chosen as FakeChosen).steps.map { it.id }
        change(roadmap) { all -> all.map { if (it.id in steps) it.copy(hue = hue) else it } }
    }

    override suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords): Ended<Unit> {
        if (words.isEmpty) drafts -= step else drafts[step] = words
        if (halfMade[roadmap.id]?.step?.id == step) halfMade -= roadmap.id
        return Ended.Made(Unit)
    }

    override suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep): Ended<Unit> {
        if (moment.roadmaps.any { it.id == roadmap.id }) {
            halfMade[roadmap.id] = step
            return Ended.Made(Unit)
        }

        val links = step.step.links.flatMap { listOf(it.title, it.url) }
        val words = (listOf(step.step.title, step.step.description) + links + step.line).filter(String::isNotBlank)
        if (words.isEmpty()) return Ended.Made(Unit)

        val change = AsideChange("draft of ${step.step.id}", words.first(), AsideDeed.NewStep, words.joinToString("\n\n"))
        setAside(moment.kept.setAside + AsideGroup(roadmap.title, AsideReason.RoadmapDeleted, listOf(change)))
        readList()
        return Ended.Made(Unit)
    }

    override suspend fun save(roadmap: String, step: String, saved: StepWords, left: StepWords): Ended<StepPage?> = act {
        change(roadmap) { steps -> steps.map { if (it.id == step) it.saved(saved) else it } }
        if (left.isEmpty) drafts -= step else drafts[step] = left
        open(roadmap).shown(step)
    }

    private fun FakeStep.saved(words: StepWords): FakeStep {
        val line = words.line
        val said = line?.words?.text.orEmpty()
        val written = when (val target = line?.target) {
            LineTarget.NewSubtask -> beside.copy(subtasks = beside.subtasks + Subtask("subtask ${++made}", said, isDone = false))
            LineTarget.NewLink -> beside.copy(links = beside.links + OwnLink("link ${++made}", link(said)))
            is LineTarget.OfSubtask ->
                beside.copy(subtasks = beside.subtasks.map { if (it.id == target.id) it.copy(label = said) else it })
            is LineTarget.OfOwnLink ->
                beside.copy(links = beside.links.map { if (it.id == target.id) it.copy(link = it.link.copy(title = said)) else it })
            null -> beside
        }

        return copy(
            title = words.name?.text ?: title,
            description = words.description?.text ?: description,
            beside = words.note?.text?.let { written.noting(it) } ?: written,
        )
    }

    private fun Beside.noting(note: String) = copy(
        note = note,
        noteBlocks = if (note.isEmpty()) emptyList() else listOf(NoteBlock(isList = false, listOf(listOf(NoteRun(note))))),
    )

    private fun link(address: String, title: String = "") =
        StepLink(address, title, address.substringAfter("://").substringBefore("/"), opens = address)

    override suspend fun change(roadmap: String, step: String, change: StepChange) = act {
        change(roadmap) { steps -> steps.map { it.changed(step, change) } }
    }

    override suspend fun clearLanded(roadmap: String, landed: LandedStep) = act {
        cleared += landed
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.copy(landed = it.landed - landed) else it } }
    }

    private fun FakeStep.changed(step: String, change: StepChange): FakeStep {
        if (change is StepChange.Open && id == change.step) return copy(after = if (change.isLinked) after + step else after - step)
        if (id != step) return this

        return when (change) {
            is StepChange.Rename -> copy(title = change.title)
            is StepChange.Recolour -> copy(hue = change.hue)
            StepChange.DeleteNote -> copy(beside = beside.noting(""))
            is StepChange.TickSubtask -> {
                val ticked = beside.subtasks.map { if (it.id == change.id) it.copy(isDone = change.isDone) else it }
                copy(beside = beside.copy(subtasks = ticked))
            }
            is StepChange.DeleteSubtask -> copy(beside = beside.copy(subtasks = beside.subtasks.filter { it.id != change.id }))
            is StepChange.DeleteOwnLink -> copy(beside = beside.copy(links = beside.links.filter { it.id != change.id }))
            is StepChange.AddLink -> copy(links = links + link(change.address, change.title))
            is StepChange.RetitleLink -> copy(links = links.map { if (it == change.link) it.copy(title = change.title) else it })
            is StepChange.DeleteLink -> copy(links = links - change.link)
            is StepChange.Require -> copy(after = if (change.isLinked) after + change.step else after - change.step)
            is StepChange.Open -> this
            is StepChange.OpenRoadmap -> copy(opens = change.roadmap?.let(::opened))
        }
    }

    private fun opened(roadmap: String): OpenedRoadmap {
        val listing = listing(moment.roadmaps.single { it.id == roadmap })
        return OpenedRoadmap(roadmap, listing.title, listing.counts)
    }

    // An address is read once this is over.
    var readsAddress: CompletableDeferred<Unit>? = null

    // Only what begins as an address does is one.
    override suspend fun address(typed: String): TypedAddress? {
        readsAddress?.await()
        val word = typed.trim()
        return if (word.startsWith("https://") && ' ' !in word) TypedAddress(word, isWhole = true) else null
    }

    override suspend fun deletionOfStep(roadmap: String, step: String) = act<Deletion> {
        deletions[step] ?: Deletion.OfStep(roadmap, step, open(roadmap).step(step).title, Belongings(), openers = null, losesWords = false)
    }

    override suspend fun deletionOfSteps(roadmap: String, chosen: Chosen) = act<Deletion> {
        Deletion.OfSteps(roadmap, chosen, roadmaps = 0, owned = null, losesWords = false)
    }

    override suspend fun deletionOfRoadmap(roadmap: String) = act {
        Deletion.OfRoadmap(roadmap, moment.roadmaps.single { it.id == roadmap }.title, openers = null, losesWords = false)
    }

    override suspend fun deletionOfFolder(folder: String) = act {
        val standing = moment.kept.folders.single { it.id == folder }
        val filed = moment.roadmaps.filter { it.folder == folder }.map { it.id }
        val hasGuide = standing.guide.isNotEmpty()
        val openers = if (filed.isEmpty()) 0 else openersElsewhere
        Deletion.OfFolder(Folder(folder, standing.name), filed, hasGuide, openers, losesWords = false)
    }

    override suspend fun delete(deletion: Deletion) = act {
        when (deletion) {
            is Deletion.OfStep -> change(deletion.roadmap) { steps -> steps.filter { it.id != deletion.step } }
            is Deletion.OfSteps -> {
                val gone = (deletion.chosen as FakeChosen).steps.map { it.id }.toSet()
                change(deletion.roadmap) { steps -> steps.filter { it.id !in gone } }
            }
            is Deletion.OfRoadmap -> {
                change { roadmaps -> roadmaps.filter { it.id != deletion.roadmap } }
                readList()
            }
            is Deletion.OfFolder -> {
                change { roadmaps -> roadmaps.filter { it.id !in deletion.roadmaps } }
                changeFolders { folders -> folders.filter { it.id != deletion.folder.id } }
                readList()
            }
        }
    }

    override suspend fun create(roadmap: NewRoadmap) = act {
        val planned = (roadmap.plan as FakePlan?)?.planned
        val steps = planned?.mapIndexed { at, step -> FakeStep("${roadmap.id}, $at", step.title, hue = step.hue) }

        change { roadmaps ->
            val begun = steps ?: listOf(FakeStep("${roadmap.id}, 0", roadmap.title))
            val title = roadmap.title.ifBlank { roadmap.plan?.title }
            listOf(FakeRoadmap(roadmap.id, title, begun, folder = roadmap.folder)) + roadmaps
        }
        readList()
    }

    override suspend fun file(roadmap: String, folder: String?) = act {
        fileNow(roadmap, folder)
        readList()
    }

    private fun fileNow(roadmap: String, folder: String?) =
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.copy(folder = folder) else it } }

    override suspend fun createFolder(name: String, roadmap: String?) = nameFolder("folder ${++made}", name, roadmap)

    override suspend fun renameFolder(folder: String, name: String) = nameFolder(folder, name, roadmap = null)

    private suspend fun nameFolder(folder: String, name: String, roadmap: String?): Ended<Unit> {
        val holder = moment.kept.folders.find { it.id != folder && it.name.equals(name.trim(), ignoreCase = true) }
        if (holder != null) return Ended.Refused(Refusal.FolderNameTaken(holder.name))
        if (roadmap != null && moment.roadmaps.none { it.id == roadmap }) return Ended.Refused(Refusal.ChangedElsewhere)

        return act {
            val guide = moment.kept.folders.find { it.id == folder }?.guide.orEmpty()
            changeFolders { folders -> folders.filter { it.id != folder } + FakeFolder(folder, name.trim(), guide) }
            roadmap?.let { fileNow(it, folder) }
            readList()
        }
    }

    override suspend fun writeGuide(folder: String, words: Typed): Ended<Unit> {
        if (moment.kept.folders.none { it.id == folder }) return Ended.Refused(Refusal.FolderGone)

        return act {
            changeFolders { folders -> folders.map { if (it.id == folder) it.copy(guide = words.text) else it } }
            readList()
        }
    }

    override suspend fun change(roadmap: String, change: RoadmapChange) = act {
        change { roadmaps -> roadmaps.map { if (it.id == roadmap) it.changed(change) else it } }
    }

    private fun FakeRoadmap.changed(change: RoadmapChange): FakeRoadmap = when (change) {
        is RoadmapChange.Rename -> copy(title = change.title)
        is RoadmapChange.File -> copy(folder = change.folder)
        is RoadmapChange.Share -> copy(sharing = sharing.copy(link = "https://windmill.works/t/$id".takeIf { change.isPublic }))
        is RoadmapChange.WriteGuide -> copy(about = about.copy(guide = change.words.text))
        is RoadmapChange.MakeKind -> copy(about = about.of(about.kinds + LegendKind("kind ${++made}", Kind(change.hue, null), isRemovable = true)))
        is RoadmapChange.NameKind -> changed(change.kind) { it.copy(kind = it.kind.copy(name = change.name.ifBlank { null })) }
        is RoadmapChange.DescribeKind -> changed(change.kind) { it.copy(description = change.description) }
        is RoadmapChange.RecolourKind -> changed(change.kind) { it.copy(kind = it.kind.copy(hue = change.hue)) }
        is RoadmapChange.DeleteKind -> copy(about = about.of(about.kinds.filter { it.id != change.id }))
    }

    private fun FakeRoadmap.changed(key: KindKey, change: (LegendKind) -> LegendKind) =
        copy(about = about.of(about.kinds.map { if (it == about.kind(key)) change(it) else it }))

    private fun RoadmapAbout.of(kinds: List<LegendKind>) =
        copy(kinds = kinds, nextHue = Hue.entries.firstOrNull { hue -> kinds.none { it.kind.hue == hue } })

    override suspend fun readPlan(text: String, into: String?): Plan? = plans[text]

    override suspend fun add(plan: Plan, roadmap: String) = act {
        val added = (plan as FakePlan).planned.mapIndexed { at, step -> FakeStep("added $at", step.title, hue = step.hue) }
        change(roadmap) { it + added }
        added.map { it.id }
    }

    private fun open(roadmap: String) = read(moment.roadmaps.single { it.id == roadmap })

    // A roadmap that no change has touched is the one that was read before it, as the phone's keeper has it.
    private val boards = mutableMapOf<String, Opened>()

    private fun read(roadmap: FakeRoadmap): Opened {
        val folders = moment.kept.folders
        val before = boards[roadmap.id]?.takeIf { it.roadmap === roadmap && it.folders === folders }

        return before ?: Opened(roadmap, folders).also { boards[roadmap.id] = it }
    }

    private fun opening(asked: FakeRoadmap?) = when {
        asked == null -> Opening.Gone
        asked.awaits != null -> Opening.OnItsWay(asked.awaits)
        asked.isRead -> Opening.Read(read(asked))
        else -> Opening.Unread
    }

    private fun listing(roadmap: FakeRoadmap): Listing {
        val counts = Counts(roadmap.steps.count { it.doneAt != null }, roadmap.steps.size)
        val isOnItsWay = roadmap.awaits != null
        return Listing(roadmap.id, roadmap.title, counts.takeIf { roadmap.isRead && !isOnItsWay }, isOnItsWay, roadmap.folder)
    }

    inner class Moment(val kept: FakeKept, val listedFrom: FakeKept) : Roadmaps {
        val roadmaps get() = kept.roadmaps

        override val listed = listedFrom.roadmaps.map(::listing)
        override val folders = listedFrom.folders.sortedBy(FakeFolder::name).map { folder ->
            ListedFolder(Folder(folder.id, folder.name), roadmaps = listed.count { it.folder == folder.id })
        }
        override val first = listedFrom.roadmaps.firstOrNull()?.id
        override val awaits get() = listedFrom.awaits
        override val setAside get() = listedFrom.setAside

        override fun find(words: String) = listed.filter { it.title.orEmpty().contains(words, ignoreCase = true) }

        override fun standing(seen: Folder): Folder? {
            val standing = folders.map { it.folder }
            return standing.find { it.id == seen.id } ?: standing.find { it.name == seen.name }
        }

        override fun root(roadmap: String): String? {
            val asked = roadmaps.find { it.id == roadmap } ?: return null
            return asked.under?.let(::root) ?: asked.id
        }

        override fun guide(folder: Folder) = kept.folders.find { it.id == folder.id }?.guide

        override suspend fun open(roadmap: String): Opening {
            val asked = roadmaps.find { it.id == roadmap }
            if (asked == null) refreshList()
            return opening(asked)
        }
    }

    // What others show, each at the address that ends with its id.
    inner class Shared : SharedRoadmaps {
        val known = mutableStateMapOf<String, FakeRoadmap>()

        // Those that somebody looks at just now, and each time that anybody began to.
        val lookedAt = mutableListOf<String>()
        val followed = mutableListOf<String>()

        // The copies that were asked for, and what the next ones come to where they are not made.
        val asked = mutableListOf<Fork>()
        var end: ForkEnd? = null
        var held: CompletableDeferred<Unit>? = null

        override suspend fun addressed(words: String): RoadmapLink? {
            val named = words.substringAfter("https://windmill.works/t/", "").ifEmpty { return null }
            return RoadmapLink(named.substringBefore("#"), named.substringAfter("?step=", "").ifEmpty { null })
        }

        override fun seen(roadmap: String) = flow {
            lookedAt += roadmap
            followed += roadmap
            try {
                emitAll(snapshotFlow { opening(known[roadmap].takeUnless { roadmap in blocked }) })
            } finally {
                lookedAt -= roadmap
            }
        }

        override fun seenWithProgress(roadmap: String) = seen(roadmap)

        override suspend fun fork(roadmap: String, copyId: String): ForkEnd {
            held?.await()
            val came = end ?: ForkEnd.Made(copyId)
            asked += Fork(copyId, came)
            return came
        }

        // The roadmaps that somebody was blocked by, and what the service answers where it does not do what it is asked.
        val blocked = mutableStateListOf<String>()
        var blockEnd: BlockEnd? = null

        override suspend fun put(block: Block): BlockEnd {
            held?.await()
            blockEnd?.let { return it }

            if (block.isBlocked) blocked += block.roadmap else blocked -= block.roadmap
            return BlockEnd.Done
        }

        override suspend fun isBlocked(roadmap: String) = roadmap in blocked

        // What Windmill was told, and why the next report does not come through.
        val reports = mutableListOf<RoadmapReport>()
        var trouble: ReportTrouble? = null

        override val reportLetters = 600

        override suspend fun report(report: RoadmapReport): ReportTrouble? {
            held?.await()
            if (trouble == null) reports += report
            return trouble
        }
    }

    inner class Opened(val roadmap: FakeRoadmap, val folders: List<FakeFolder>) : OpenRoadmap {
        private val names = mapOf(Hue.Olive to "Learn", Hue.Terracotta to "Build", Hue.Gold to "Milestone")
        private val byId = roadmap.steps.associateBy { it.id }
        private val followers = roadmap.steps.flatMap { step -> step.after.map { it to step } }.groupBy({ it.first }, { it.second })

        // How many steps in a row are to be done before each.
        private val toGo = mutableMapOf<String, Int>().apply { roadmap.steps.forEach { count(it) } }

        private fun MutableMap<String, Int>.count(step: FakeStep): Int = this[step.id]
            ?: (step.after.mapNotNull(byId::get).filter { it.doneAt == null }.maxOfOrNull { count(it) + 1 } ?: 0)
                .also { this[step.id] = it }

        val locked = roadmap.steps.filter { it.doneAt == null && toGo.getValue(it.id) > 0 }.sortedBy { toGo.getValue(it.id) }

        override val id = roadmap.id
        override val title = roadmap.title
        override val counts = Counts(roadmap.steps.count { it.doneAt != null }, roadmap.steps.size)
        override val kinds = Hue.entries.map(::kind)
        override val kindsInUse = kinds.filter { kind -> roadmap.steps.any { it.hue == kind.hue } }
        override val isSubtree = roadmap.under != null
        override val takesSteps = roadmap.steps.size < 5_000
        override val sharing = roadmap.sharing.takeIf { roadmap.under == null }
        override val landed = roadmap.landed

        fun step(id: String) = byId.getValue(id)

        private fun kind(hue: Hue) = Kind(hue, names[hue])

        private fun row(step: FakeStep, words: String): StepRow {
            val at = step.description.indexOf(words, ignoreCase = true)
            val isNamed = step.title.orEmpty().contains(words, ignoreCase = true)
            val unlocks = followers[step.id].orEmpty().filter { it.doneAt == null }

            return StepRow(
                step.id,
                step.title,
                kind(step.hue),
                found = if (isNamed || at < 0) null else Excerpt(step.description, at until at + words.length),
                unlocks = if (unlocks.isEmpty()) null else Unlocks(unlocks.first().title, unlocks.size - 1),
                opens = step.opens,
                toGo = toGo.getValue(step.id).takeIf { it > 0 },
                doneAt = step.doneAt,
                canBeDeleted = roadmap.steps.size > 1,
            )
        }

        override suspend fun board(query: BoardQuery): Board {
            val found = roadmap.steps.filter { step ->
                val said = step.title.orEmpty() + "\n" + step.description
                (query.kinds.isEmpty() || step.hue in query.kinds) && said.contains(query.words, ignoreCase = true)
            }.map { it.id }.toSet()

            fun group(steps: List<FakeStep>) = Group(steps.filter { it.id in found }, query.words)
            return FakeBoard(
                group(roadmap.steps.filter { it.doneAt == null && toGo.getValue(it.id) == 0 }),
                group(locked),
                group(roadmap.steps.filter { it.doneAt != null }.sortedByDescending { it.doneAt }),
                hidesRevealed = query.revealed != null && query.revealed in byId && query.revealed !in found,
            )
        }

        override suspend fun names() = roadmap.steps.reversed().mapNotNull { step -> step.title?.let { it to step.id } }.toMap()

        override suspend fun page(step: String) = if (step in byId) shown(step) else null

        override suspend fun page(step: NewStep) = with(step).shown(step.id)

        // This roadmap as it would be with the step.
        private fun with(step: NewStep): Opened {
            val others = roadmap.steps.map { if (it.id in step.opens) it.copy(after = it.after + step.id) else it }
            return Opened(roadmap.copy(steps = others + made(step)), folders)
        }

        fun shown(id: String): StepPage {
            val step = step(id)
            val requires = step.after.mapNotNull(byId::get).map(::placed)

            return StepPage(
                placed(step),
                step.description,
                step.links,
                requires = requires.sortedBy { it.state == StepState.Done },
                opens = followers[id].orEmpty().map(::placed),
                relocks = if (step.doneAt == null) 0 else followers[id].orEmpty().count { it.doneAt == null && toGo.getValue(it.id) == 0 },
                setAside = step.setAside,
                beside = step.beside,
                link = roadmap.sharing.link?.let { "$it#?step=$id" },
                unsaved = drafts[id] ?: StepWords(),
            )
        }

        private fun placed(step: FakeStep): PlacedStep {
            val state = when {
                step.doneAt != null -> StepState.Done
                toGo.getValue(step.id) > 0 -> StepState.Locked
                else -> StepState.UpNext
            }
            return PlacedStep(row(step, ""), state)
        }

        // More than three steps that were added at one moment share a row.
        override suspend fun activity(step: String?): List<ActivityDay> {
            val steps = roadmap.steps.reversed().filter { step == null || it.id == step }
            val completed = steps.filter { it.doneAt != null }.map { StepMoment(it.id, it.title, it.hue, isCompletion = true, it.doneAt!!) }
            val added = steps.filter { it.addedAt != null }.map { StepMoment(it.id, it.title, it.hue, isCompletion = false, it.addedAt!!) }

            val rows = completed.map(::listOf) + added.groupBy(StepMoment::at).values.flatMap { if (it.size > 3) listOf(it) else it.map(::listOf) }
            val days = rows.sortedByDescending { it.first().at }.groupBy { LocalDate.ofInstant(it.first().at, UTC) }
            val today = LocalDate.ofInstant(now, UTC)
            return listOf(
                ActivityDay(DayName.Today, days[today].orEmpty()),
                ActivityDay(DayName.Yesterday, days[today.minusDays(1)].orEmpty()),
                ActivityDay(DayName.Earlier, days.filterKeys { it < today.minusDays(1) }.values.flatten()),
            ).filter { it.rows.isNotEmpty() }
        }

        override suspend fun about(): RoadmapAbout {
            if (roadmap.about.isOwned) return roadmap.about

            val named = folders.sortedBy(FakeFolder::name).map { Folder(it.id, it.name) }
            return roadmap.about.copy(folders = named, folder = roadmap.folder)
        }

        override suspend fun exported(shownName: String) = RoadmapFile("$shownName.md", "# $shownName")

        override suspend fun choices(step: LinkedStep, side: LinkedSide, words: String, leading: List<String>) = when (step) {
            is LinkedStep.Standing -> choices(step.step, side, words, leading)
            is LinkedStep.New -> with(step.step).choices(step.step.id, side, words, leading)
        }

        private suspend fun choices(step: String, side: LinkedSide, words: String, leading: List<String>): StepChoices? {
            val page = page(step) ?: return null
            val linked = when (side) {
                LinkedSide.Requires -> page.requires
                LinkedSide.Opens -> page.opens
            }.map { it.row.id }
            val loops = when (side) {
                LinkedSide.Requires -> reached(step) { followers[it].orEmpty().map(FakeStep::id) }
                LinkedSide.Opens -> reached(step) { byId.getValue(it).after }
            }

            val found = roadmap.steps.filter { it.id != step && it.title.orEmpty().contains(words, ignoreCase = true) }
            val (looping, offered) = found.partition { it.id in loops && it.id !in linked }
            return FakeChoices(
                Listed(offered.sortedBy { it.id !in leading }.map { ChoiceStep(placed(it), it.id in linked) }),
                Listed(looping.map(::placed)),
            )
        }

        private fun reached(step: String, next: (String) -> Collection<String>): Set<String> =
            next(step).flatMap { reached(it, next) + it }.toSet()

        // A step stands under those it waits for, beside the others that do.
        override suspend fun graph(earlier: Graph?): Graph {
            val rows = roadmap.steps.map { row(it, words = "") }
            val states = roadmap.steps.map { step ->
                when {
                    step.doneAt != null -> StepState.Done
                    toGo.getValue(step.id) > 0 -> StepState.Locked
                    else -> StepState.UpNext
                }
            }
            val last = earlier as FakeGraph?
            val shape = roadmap.steps.map { it.id to it.after }
            val sides = roadmap.steps.map { it.nameAt }

            return FakeGraph(shape, rows, states, sides, if (last?.shape == shape) last.seats else fakeSeats(roadmap.steps))
        }

        override suspend fun openable(): Openable = FakeOpenable(moment.roadmaps, roadmap.id)

        override suspend fun landing(requires: List<String>): Landing {
            val waits = requires.mapNotNull(byId::get).filter { it.doneAt == null }
            if (waits.isEmpty()) return Landing(StepState.UpNext)
            return Landing(StepState.Locked, waits.size, waits.singleOrNull()?.title)
        }

        private inner class Group(val steps: List<FakeStep>, private val words: String) : Steps {
            override val count = steps.size

            override fun window(first: Int, size: Int): List<StepRow> {
                windows++
                return steps.drop(first).take(size).map { row(it, words) }
            }

            override fun place(step: String) = steps.indexOfFirst { it.id == step }.takeIf { it >= 0 }
        }

        private inner class FakeBoard(
            override val upNext: Group,
            override val locked: Group,
            override val done: Group,
            override val hidesRevealed: Boolean,
        ) : Board {
            override fun chosen(choice: Choice): Chosen {
                val all = upNext.steps + locked.steps + done.steps
                val steps = all.filter { choice.holds(it.id) }
                return FakeChosen(steps, isEverything = steps.size == all.size, steps.map { it.hue }.distinct().map(::kind))
            }
        }
    }
}

private class FakeOpenable(private val roadmaps: List<FakeRoadmap>, private val from: String) : Openable {
    private val byId = roadmaps.associateBy { it.id }

    override suspend fun above(roadmap: String): List<String> {
        val under = byId[roadmap]?.under ?: return emptyList()
        return above(under) + under
    }

    override suspend fun row(roadmap: String) = byId[roadmap]?.let { row(it) }

    override suspend fun rows(words: String, unfolded: Set<String>): List<OpenableRow> {
        val named = roadmaps.filter { it.title.orEmpty().contains(words, ignoreCase = true) }.map { it.id }
        val found = named.flatMap { above(it) + it }.toSet()
        val shown = if (words.isEmpty()) roadmaps.filter { unfolded.containsAll(above(it.id)) } else roadmaps.filter { it.id in found }

        return shown.map { row(it) }
    }

    private suspend fun row(roadmap: FakeRoadmap): OpenableRow {
        val counts = Counts(roadmap.steps.count { it.doneAt != null }, roadmap.steps.size)
        val leadsBack = when {
            roadmap.id == from -> LeadsBack.This
            roadmap.id in above(from) -> LeadsBack.Holds
            from in reached(roadmap.id, emptySet()) -> LeadsBack.Opens
            else -> null
        }

        return OpenableRow(roadmap.id, roadmap.title, counts, above(roadmap.id).size, roadmaps.any { it.under == roadmap.id }, leadsBack)
    }

    private fun reached(roadmap: String, before: Set<String>): Set<String> {
        if (roadmap in before) return before
        return byId[roadmap]?.steps.orEmpty().mapNotNull { it.opens?.id }.fold(before + roadmap) { all, next -> reached(next, all) }
    }
}

private class FakeChoices(override val offered: Rows<ChoiceStep>, override val looping: Rows<PlacedStep>) : StepChoices

class FakeChosen(val steps: List<FakeStep>, override val isEverything: Boolean, worn: List<Kind>) : Chosen {
    override val count = steps.size
    override val kind = worn.singleOrNull()
    override val kinds = worn.size
}
