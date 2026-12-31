package works.windmill.roadmap.kept

import java.time.Instant
import kotlinx.serialization.Serializable

// A person's roadmaps as they stood at one moment. It never changes: once anything does, another one takes its place, and
// what was read from this one still shows what it showed.
interface Roadmaps {
    // The last changed first, as they stood when the list was last read: `RoadmapStore.refreshList` brings it up to date.
    val listed: List<Listing>

    // By name.
    val folders: List<ListedFolder>

    // The one to show before a person has chosen: the last that was open, or else the last changed. None where there is none.
    val first: String?

    // The changes that wait for the person since no roadmap holds them.
    val setAside: List<AsideGroup>

    // What the rest of them waits for. None where all are listed, so that only then a list with nothing in it is empty.
    val awaits: Awaits?

    // Those that go by these words, in the same order.
    fun find(words: String): List<Listing>

    // The folder that one seen earlier is now, which may have another name since, or have become one with its twin. None once
    // it is deleted.
    fun standing(seen: Folder): Folder?

    // The listed one that a roadmap of the person's own stands in, itself where it is listed. None of any other.
    fun root(roadmap: String): String?

    // What the roadmaps of a folder are for, which each of them says before its own guide. Empty where nobody wrote it, and
    // none once the folder is deleted.
    fun guide(folder: Folder): String?

    suspend fun open(roadmap: String): Opening
}

// Whether a roadmap or its name may still come, so that nobody can say that none goes by some words.
internal val Roadmaps.areComing get() = awaits != null || listed.any(Listing::isOnItsWay)

internal val Roadmaps.asideCount get() = setAside.sumOf { it.changes.size }

// Those in one folder, or those in none.
internal fun Roadmaps.filed(folder: Folder?) = listed.filter { it.folder == folder?.id }

// None once it is deleted.
internal fun Roadmaps.listing(roadmap: String): Listing? = listed.find { it.id == roadmap }

// Without a title it is yet to be named, unless it is still on its way here. `folder` is the id of the one it is in.
data class Listing(
    val id: String,
    val title: String?,
    val counts: Counts?,
    val isOnItsWay: Boolean = false,
    val folder: String? = null,
)

@Serializable
data class Folder(val id: String, val name: String)

// `roadmaps` counts all that are listed in it.
data class ListedFolder(val folder: Folder, val roadmaps: Int)

// What a roadmap waits for that is not all here.
enum class Awaits {
    // It comes by itself.
    Answers,
    Network,

    // The person is not signed in any more.
    SignIn,

    // The service has no more answers for this version of the app.
    Update,
}

data class Counts(val done: Int, val total: Int)

sealed interface Opening {
    data class Read(val roadmap: OpenRoadmap) : Opening

    data class OnItsWay(val awaits: Awaits) : Opening

    // What this device holds of it cannot be read.
    data object Unread : Opening

    data object Gone : Opening
}

// One roadmap at that same moment.
interface OpenRoadmap {
    val id: String
    val title: String?
    val counts: Counts

    // It stands under a step of another one.
    val isSubtree: Boolean

    // The six kinds there are to choose from, and those of them that narrow a Board, each in the legend's order. Steps that
    // all wear one leave nothing to narrow.
    val kinds: List<Kind>
    val kindsInUse: List<Kind>

    // Not once it holds as many steps as a roadmap may.
    val takesSteps: Boolean

    // None of one that a step owns, which is seen by whoever sees the roadmap of that step.
    val sharing: Sharing?

    // Those of its steps that the person has yet to be told of. None of somebody else's.
    val landed: List<LandedStep>

    suspend fun board(query: BoardQuery): Board

    // Its steps as a map, which takes the seats of an earlier one of this roadmap where they still hold. None where no layout
    // can seat them.
    suspend fun graph(earlier: Graph?): Graph?

    // None of a step that is not there.
    suspend fun page(step: String): StepPage?

    // The page that a step still to be made would have. A step it was linked to that is gone since is left out.
    suspend fun page(step: NewStep): StepPage?

    // What happened to its steps, or to one of them alone, on the days of the phone's calendar. None where that has no day.
    suspend fun activity(step: String? = null): List<ActivityDay>?

    // What it says of itself beside its steps. None where that was not read.
    suspend fun about(): RoadmapAbout?

    // The whole of it as a file, which goes by the name that the roadmap is shown by.
    suspend fun exported(shownName: String): RoadmapFile?

    // The steps that can be linked to one, the `leading` ones first. None of a step that is not there.
    suspend fun choices(step: LinkedStep, side: LinkedSide, words: String, leading: List<String>): StepChoices?

    // The roadmaps that one of its steps may open, and those that lead back here. None where they cannot be read.
    suspend fun openable(): Openable?

    // The ids of its steps by their names. Of several that share one it is the first of the roadmap's order.
    suspend fun names(): Map<String, String>

    // Where a new step would stand that follows these.
    suspend fun landing(requires: List<String>): Landing
}

@Serializable
enum class Hue { Terracotta, Olive, Gold, Brick, Sky, Plum }

// Without a name of the person's own a kind goes by its colour.
data class Kind(val hue: Hue, val name: String?)

enum class StepState { UpNext, Locked, Done }

enum class BoardOrder { Nearest, Newest, Oldest }

// What a Board shows. `branch` is the step that all of them come after, and `revealed` one that has just been made.
data class BoardQuery(
    val order: BoardOrder = BoardOrder.Nearest,
    val kinds: Set<Hue> = emptySet(),
    val words: String = "",
    val branch: String? = null,
    val isDoneUnfolded: Boolean = false,
    val revealed: String? = null,
)

// The steps that a query finds, in their three groups. It is frozen, so every window of it is of the same moment.
interface Board {
    val upNext: Steps
    val locked: Steps

    // Counted whole, and read only where the query unfolds it or nothing else is left to do.
    val done: Steps

    // The query leaves out the very step it is to reveal.
    val hidesRevealed: Boolean

    // What a choice comes to on this Board.
    fun chosen(choice: Choice): Chosen
}

// A long list, read in windows. One is asked for while a frame is drawn, so it is to come from memory.
interface Rows<out T> {
    val count: Int

    // Fewer than `size` where the list ends.
    fun window(first: Int, size: Int): List<T>
}

interface Steps : Rows<StepRow> {
    // Where a step stands among them, or none where it does not.
    fun place(step: String): Int?
}

// A step as a row says it. What is not true of its state is none.
data class StepRow(
    val id: String,
    val title: String?,
    val kind: Kind,
    // What the search has found in the description, where the name does not hold it.
    val found: Excerpt? = null,
    val unlocks: Unlocks? = null,
    val opens: OpenedRoadmap? = null,
    val toGo: Int? = null,
    val doneAt: Instant? = null,
    // Not the one starting step that a roadmap keeps.
    val canBeDeleted: Boolean = true,
)

// A line cut from longer words, with an ellipsis where it begins within them, and the part of it that was searched for.
data class Excerpt(val words: String, val found: IntRange)

// The first step that this one unlocks, and how many more.
data class Unlocks(val title: String?, val more: Int)

// The roadmap that a step stands for. One that the step only points at has a title to be told by, and one that it owns is
// named as the step is. Only a Readable one has counts.
data class OpenedRoadmap(
    val id: String,
    val title: String? = null,
    val counts: Counts? = null,
    val state: OpenedState = OpenedState.Readable,
    // Made under the step, whose roadmap it stands in and with which it goes.
    val isOwned: Boolean = false,
    // The title of the roadmap that it stands in, where that is another one, and whether its own says too little without.
    val home: String? = null,
    val hasNamesake: Boolean = false,
) {
    val leads get() = state != OpenedState.Missing
}

enum class OpenedState { Readable, LoopsBack, Missing, OnItsWay }

// The steps a person has ticked, or all that the Board shows but for these.
@Serializable
data class Choice(val steps: Set<String> = emptySet(), val isAllBut: Boolean = false) {
    fun holds(step: String) = (step in steps) != isAllBut

    fun toggled(step: String) = copy(steps = if (step in steps) steps - step else steps + step)
}

// Holds the very steps, so that what is asked about them and what is done to them are the same.
interface Chosen {
    val count: Int
    val isEverything: Boolean

    // The kind they all wear, where it is one.
    val kind: Kind?
    val kinds: Int
}

// `needs` is the title of the one step it would wait for, and `waitsFor` how many there are.
data class Landing(val state: StepState, val waitsFor: Int = 0, val needs: String? = null)
