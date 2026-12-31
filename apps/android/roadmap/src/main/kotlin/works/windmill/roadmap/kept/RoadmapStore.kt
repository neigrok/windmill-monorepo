package works.windmill.roadmap.kept

import kotlinx.serialization.Serializable

// Where the roadmaps are kept, and all that a person does to them. By the time an act is answered, the room has been given
// the `Roadmaps` that follow from it, all but their list.
interface RoadmapStore {
    val limits: Limits
    val shared: SharedRoadmaps
    val views: LeftViews

    // Ids for what is still to be made, or none where the store cannot say. What is made twice under one id is made once,
    // and answered alike, so a tap can be repeated after an answer was lost.
    suspend fun newRoadmapId(): String?

    // The step that was left half made in this roadmap, or a new one whose id is free within it. Without a name it takes this
    // one, and it stands after that step too.
    suspend fun beginStep(roadmap: String, named: String, after: String?): HalfMadeStep?

    // The room shows this one from now on, and opens on it the next time.
    suspend fun remember(roadmap: String)

    // For a screen that shows the list. Whoever lists the roadmaps reads each of them, which takes far longer than the Board
    // of one, so whatever has changed since waits for this until it is in `Roadmaps.listed`.
    suspend fun refreshList()

    // Ticks a step off or takes that back, and answers with the steps this has unlocked.
    suspend fun mark(roadmap: String, step: String, isDone: Boolean): Ended<Set<String>>

    suspend fun create(step: NewStep): Ended<Unit>

    suspend fun recolour(roadmap: String, chosen: Chosen, hue: Hue): Ended<Unit>

    // Keeps what is typed on a step's page until it is saved, however the app ends. The words are for whoever the roadmap was
    // shown to, and it may be gone by now: then they are set aside.
    suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords): Ended<Unit>

    // The same for a step until it is made, and for what was chosen of it.
    suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep): Ended<Unit>

    // Saves these words, while those that are `left` go on being kept, and answers with the page as it then stands, or with
    // none where that cannot be read. What was not saved is kept.
    suspend fun save(roadmap: String, step: String, saved: StepWords, left: StepWords): Ended<StepPage?>

    suspend fun change(roadmap: String, step: String, change: StepChange): Ended<Unit>

    // The person was told of it, so it is told no more.
    suspend fun clearLanded(roadmap: String, landed: LandedStep): Ended<Unit>

    // None of a text that is no web address.
    suspend fun address(typed: String): TypedAddress?

    // What a deletion would take, to be asked about. Refused where the roadmap would keep no starting step. Of a choice that
    // is one step it says what that step's own deletion does.
    suspend fun deletionOfStep(roadmap: String, step: String): Ended<Deletion>

    suspend fun deletionOfSteps(roadmap: String, chosen: Chosen): Ended<Deletion>

    suspend fun deletionOfRoadmap(roadmap: String): Ended<Deletion.OfRoadmap>

    suspend fun deletionOfFolder(folder: String): Ended<Deletion.OfFolder>

    // Takes just what was asked about. What is gone already is deleted.
    suspend fun delete(deletion: Deletion): Ended<Unit>

    // Takes the changes set aside that these roadmaps show, by their ids, and nothing that came to them since.
    suspend fun discard(from: Roadmaps, changes: Set<String>): Ended<Unit>

    suspend fun create(roadmap: NewRoadmap): Ended<Unit>

    suspend fun change(roadmap: String, change: RoadmapChange): Ended<Unit>

    // From the list, whether it can be opened or not: into the folder with this id, or out of every one.
    suspend fun file(roadmap: String, folder: String?): Ended<Unit>

    // With the roadmap it is made for, where there is one.
    suspend fun createFolder(name: String, roadmap: String?): Ended<Unit>

    suspend fun renameFolder(folder: String, name: String): Ended<Unit>

    // An empty guide is none.
    suspend fun writeGuide(folder: String, words: Typed): Ended<Unit>

    // The steps that a text holds, for a new roadmap or `into` one there is. None where it holds none.
    suspend fun readPlan(text: String, into: String?): Plan?

    // Adds a plan that was read into this roadmap, and answers with its steps, the first one first.
    suspend fun add(plan: Plan, roadmap: String): Ended<List<String>>
}

// Whether a person left each roadmap on its Graph or on its Board, where it opens again. It outlives the app.
interface LeftViews {
    fun isGraph(roadmap: String): Boolean

    fun leave(roadmap: String, isGraph: Boolean)
}

// How many characters each may have.
data class Limits(
    val stepTitle: Int,
    val description: Int,
    val roadmapTitle: Int,
    val note: Int,
    val subtask: Int,
    val linkTitle: Int,
    val guide: Int,
    val kindName: Int,
    val kindDescription: Int,
    val folderName: Int,
)

// Without a plan it begins with one step, named as the roadmap. `folder` is the id of the one it is made in.
data class NewRoadmap(val id: String, val title: String, val plan: Plan?, val folder: String? = null)

// What was read from a text and is not yet anywhere.
interface Plan {
    val title: String?
    val branches: Int
    val done: Int
    val notes: Int
    val steps: Rows<PlannedStep>

    // The same plan under the name that a new roadmap is given, which its first step may take.
    fun named(title: String): Plan
}

data class PlannedStep(val title: String?, val hue: Hue, val state: StepState)

sealed interface Ended<out T> {
    data class Made<T>(val value: T) : Ended<T>

    data class Refused(val why: Refusal) : Ended<Nothing>

    data object NotWritten : Ended<Nothing>
}

// Why something was not done. A roadmap that is full holds as many steps as it may.
@Serializable
sealed interface Refusal {
    @Serializable
    data object Full : Refusal

    @Serializable
    data object KeepsOneStart : Refusal

    // A step or a roadmap is not as it was, or is gone.
    @Serializable
    data object ChangedElsewhere : Refusal

    // Another line has taken the place of this one since it was typed over.
    @Serializable
    data object Overtaken : Refusal

    // No roadmap can hold it.
    @Serializable
    data object Unfit : Refusal

    // The ways in which a roadmap that a step would open leads back to it.
    @Serializable
    data object IsThisRoadmap : Refusal

    @Serializable
    data object HoldsThisRoadmap : Refusal

    @Serializable
    data object OpensThisRoadmap : Refusal

    // No app on the phone takes the link.
    @Serializable
    data object NothingOpens : Refusal

    @Serializable
    data object NotExported : Refusal

    // The kind cannot be deleted while steps wear it.
    @Serializable
    data object KindIsWorn : Refusal

    // `holder` is how the folder that has the name spells it.
    @Serializable
    data class FolderNameTaken(val holder: String) : Refusal

    @Serializable
    data object FolderGone : Refusal

    @Serializable
    data object FullOfFolders : Refusal

    @Serializable
    data object Other : Refusal
}

// What a person is asked about, and what goes with it.
sealed interface Deletion {
    // Words that were typed there and never saved go too.
    val losesWords: Boolean

    // Something goes of this roadmap, or all of it.
    fun touches(roadmap: String): Boolean

    data class OfStep(
        val roadmap: String,
        val step: String,
        val title: String?,
        val belongings: Belongings,
        // The steps elsewhere that open the roadmap this one owns.
        val openers: Openers?,
        override val losesWords: Boolean,
    ) : Deletion {
        override fun touches(roadmap: String) = roadmap == this.roadmap
    }

    // `owned` is the title of the one roadmap that goes with them, where it is one.
    data class OfSteps(
        val roadmap: String,
        val chosen: Chosen,
        val roadmaps: Int,
        val owned: String?,
        override val losesWords: Boolean,
    ) : Deletion {
        override fun touches(roadmap: String) = roadmap == this.roadmap
    }

    data class OfRoadmap(
        val roadmap: String,
        val title: String?,
        val openers: Openers?,
        override val losesWords: Boolean,
    ) : Deletion {
        override fun touches(roadmap: String) = roadmap == this.roadmap
    }

    // `roadmaps` are the ids of those that were in it when it was asked about, and go with it. `openers` counts the steps
    // elsewhere that open one of them, where they can be counted.
    data class OfFolder(
        val folder: Folder,
        val roadmaps: List<String>,
        val hasGuide: Boolean,
        val openers: Int?,
        override val losesWords: Boolean,
    ) : Deletion {
        // Then nobody has to be asked.
        val holdsNothing get() = roadmaps.isEmpty() && !hasGuide

        // Its roadmaps stay, and are in none.
        val folderOnly get() = copy(roadmaps = emptyList())

        override fun touches(roadmap: String) = roadmap in roadmaps
    }
}

// What a step has of its own.
data class Belongings(val subtree: Subtree? = null, val hasNote: Boolean = false, val subtasks: Int = 0, val links: Int = 0) {
    // A roadmap whose steps have not been read is one thing.
    val count get() = (subtree?.let { it.steps ?: 1 } ?: 0) + (if (hasNote) 1 else 0) + subtasks + links
}

// The roadmap that a step owns. Without a number its steps have not been read.
data class Subtree(val steps: Int?)

// Steps that open what is deleted, or one of its subtrees too, in so many roadmaps. The first two are named where they can
// be.
data class Openers(val steps: Int, val roadmaps: Int, val named: List<String>, val openSubtrees: Boolean)
