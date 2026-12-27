package works.windmill.roadmap.kept

// Where the roadmaps are kept, and all that a person does to them. By the time an act is answered, the room has been given
// the `Roadmaps` that follow from it.
interface RoadmapStore {
    val limits: Limits

    // Ids for what is still to be made, or none where the store cannot say. What is made twice under one id is made once,
    // and answered alike, so a tap can be repeated after an answer was lost.
    suspend fun newRoadmapId(): String?

    suspend fun newStepId(): String?

    // The room shows this one from now on, and opens on it the next time.
    suspend fun remember(roadmap: String)

    // Ticks a step off or takes that back, and answers with the steps this has unlocked.
    suspend fun mark(roadmap: String, step: String, isDone: Boolean): Ended<Set<String>>

    suspend fun create(step: NewStep): Ended<Unit>

    suspend fun recolour(roadmap: String, chosen: Chosen, hue: Hue): Ended<Unit>

    // What a deletion would take, to be asked about. Refused where the roadmap would keep no starting step. Of a choice that
    // is one step it says what that step's own deletion does.
    suspend fun deletionOfStep(roadmap: String, step: String): Ended<Deletion>

    suspend fun deletionOfSteps(roadmap: String, chosen: Chosen): Ended<Deletion>

    suspend fun deletionOfRoadmap(roadmap: String): Ended<Deletion.OfRoadmap>

    // Takes just what was asked about. What is gone already is deleted.
    suspend fun delete(deletion: Deletion): Ended<Unit>

    suspend fun create(roadmap: NewRoadmap): Ended<Unit>

    suspend fun rename(roadmap: String, title: String): Ended<Unit>

    // The steps that a text holds, for a new roadmap or `into` one there is. None where it holds none.
    suspend fun readPlan(text: String, into: String?): Plan?

    // Adds a plan that was read into this roadmap, and answers with its steps, the first one first.
    suspend fun add(plan: Plan, roadmap: String): Ended<List<String>>
}

// How many characters each may have.
data class Limits(val stepTitle: Int, val description: Int, val roadmapTitle: Int)

data class NewStep(val id: String, val roadmap: String, val title: String, val description: String, val after: String?)

// Without a plan it begins with one step, named as the roadmap.
data class NewRoadmap(val id: String, val title: String, val plan: Plan?)

// What was read from a text and is not yet anywhere.
interface Plan {
    val title: String?
    val branches: Int
    val done: Int
    val notes: Int
    val steps: Rows<PlannedStep>
}

data class PlannedStep(val title: String?, val hue: Hue, val state: StepState)

sealed interface Ended<out T> {
    data class Made<T>(val value: T) : Ended<T>

    data class Refused(val why: Refusal) : Ended<Nothing>

    data object NotWritten : Ended<Nothing>
}

// Full holds as many steps as a roadmap may. ChangedElsewhere is a step or a roadmap that is not as it was, or is gone.
// Unfit is what no roadmap can hold.
enum class Refusal { Full, KeepsOneStart, ChangedElsewhere, Unfit, Other }

// What a person is asked about, and what goes with it.
sealed interface Deletion {
    val roadmap: String

    // Words that were typed there and never saved go too.
    val losesWords: Boolean

    data class OfStep(
        override val roadmap: String,
        val step: String,
        val title: String?,
        val belongings: Belongings,
        // The steps elsewhere that open the roadmap this one owns.
        val openers: Openers?,
        override val losesWords: Boolean,
    ) : Deletion

    // `owned` is the title of the one roadmap that goes with them, where it is one.
    data class OfSteps(
        override val roadmap: String,
        val chosen: Chosen,
        val roadmaps: Int,
        val owned: String?,
        override val losesWords: Boolean,
    ) : Deletion

    data class OfRoadmap(
        override val roadmap: String,
        val title: String?,
        val openers: Openers?,
        override val losesWords: Boolean,
    ) : Deletion
}

// What a step has of its own.
data class Belongings(val subtree: Subtree? = null, val hasNote: Boolean = false, val subtasks: Int = 0, val links: Int = 0)

// The roadmap that a step owns. Without a number its steps have not been read.
data class Subtree(val steps: Int?)

// Steps that open what is deleted, or one of its subtrees too, in so many roadmaps. The first two are named where they can
// be.
data class Openers(val steps: Int, val roadmaps: Int, val named: List<String>, val openSubtrees: Boolean)
