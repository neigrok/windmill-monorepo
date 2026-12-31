package works.windmill.gym.coach

import java.time.Instant
import kotlinx.serialization.Serializable
import works.windmill.gym.routines.SetTarget

// What Coach and the person's agents asked to change, as it stood when it was read, the newest first. A window of it comes
// from memory.
interface Proposals {
    // Whether every proposal is here. Until it is, nobody can say that there is none, or that one is gone.
    val isWhole: Boolean

    val count: Int

    // Fewer than `size` where they end.
    fun window(first: Int, size: Int): List<Proposal>

    fun find(proposal: ProposalId): Proposal?

    // The newest that waits on a routine.
    fun waitingOn(routine: String): Proposal?
}

@Serializable
sealed interface ProposalId {
    val id: String

    @Serializable
    data class OfRoutine(override val id: String) : ProposalId

    @Serializable
    data class OfWorkout(override val id: String) : ProposalId
}

data class Proposal(
    val id: ProposalId,
    val target: ProposalTarget,
    val standing: ProposalStanding,
    // What the account made of an Apply that it did not follow, until something is said to it anew.
    val notApplied: NotApplied?,
    // It was decided here, and the account has yet to say what it makes of that.
    val isUnanswered: Boolean,
    // The movement that was logged since, where that is what left it behind.
    val loggedSince: String?,
    val summary: String,
    val author: Author,
    // The conversation it was made in, none where that is gone.
    val conversation: String?,
    // When the account took it, none until it has.
    val madeAt: Instant?,
    val settledAt: Instant?,
    // When the routine it removes was last done, none where nobody can say or it never was.
    val lastDoneAt: Instant?,
    // None where it was decided before anybody counted them.
    val countOfChanges: Int?,
    val changes: List<Change>,
    // How many movements it leaves as they are.
    val unchanged: Int,
)

sealed interface ProposalTarget {
    // By the name it had then, or has. None where it is gone and nobody kept it.
    data class OfRoutine(val id: String, val name: String?, val isRemoval: Boolean) : ProposalTarget

    data class OfWorkout(val id: String) : ProposalTarget
}

sealed interface Author {
    data object Coach : Author

    // One the person connected, by the name it gave.
    data class Agent(val name: String?) : Author
}

enum class Verdict { Apply, Dismiss }

sealed interface ProposalStanding {
    data object Waiting : ProposalStanding

    data class Decided(val verdict: Verdict) : ProposalStanding

    // It can no longer be applied, and why.
    data class Outdated(val by: OutdatedBy) : ProposalStanding
}

sealed interface NotApplied {
    data class Outdated(val by: OutdatedBy) : NotApplied

    // It was answered on another device before.
    data object Settled : NotApplied

    data object RoutineGone : NotApplied

    data object Other : NotApplied
}

enum class OutdatedBy { Replaced, RoutineChanged, Superseded, WorkoutFinished, WorkoutChanged, WorkoutMoved }

// A new name, which is of no movement, or what becomes of one.
data class Change(val kind: ChangeKind, val movement: String?, val values: List<ChangedValue>)

enum class ChangeKind { Renamed, Moved, Retargeted, Removed, Added }

// What stands on the two sides of a change.
sealed interface Sides<out T> {
    data class Changed<T>(val from: T, val to: T) : Sides<T>

    data class Same<T>(val value: T) : Sides<T>

    data class New<T>(val value: T) : Sides<T>

    data class Gone<T>(val value: T) : Sides<T>
}

// Reps that are none are as many as go, a load that is none is last time's, and a rest that is none is the app's own.
// Places and sets are counted from none.
sealed interface ChangedValue {
    data class Name(val sides: Sides<String>) : ChangedValue

    data class Place(val sides: Sides<Int>) : ChangedValue

    data class CountOfSets(val sides: Sides<Int>) : ChangedValue

    data class Reps(val sides: Sides<Int?>) : ChangedValue

    data class Load(val sides: Sides<Double?>) : ChangedValue

    data class Target(val sides: Sides<List<SetTarget>>) : ChangedValue

    data class OfSet(val number: Int, val sides: Sides<SetTarget>) : ChangedValue

    data class Rest(val sides: Sides<Int?>) : ChangedValue
}

// Why a decision is not done.
sealed interface DecisionRefusal {
    // The other thing was said to it before.
    data class Settled(val verdict: Verdict) : DecisionRefusal

    data class Outdated(val by: OutdatedBy) : DecisionRefusal

    data object Gone : DecisionRefusal

    // A set it asks for is one that no plan takes.
    data object Targets : DecisionRefusal

    data object Other : DecisionRefusal
}
