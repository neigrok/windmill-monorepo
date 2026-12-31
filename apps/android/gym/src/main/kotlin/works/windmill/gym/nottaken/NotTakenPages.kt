package works.windmill.gym.nottaken

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.Serializable

// What lies over the log of the workouts that the account has not taken, from the lowest up, and all that was typed there.
// Android keeps it for an app it has ended, by these names.
@Serializable
data class OpenNotTaken(
    val isList: Boolean = false,
    val workout: String? = null,
    val fix: OpenFix? = null,
    val isDiscardAsked: Boolean = false,
) {
    val holdsWords get() = fix != null && (fix.isChanged || fix.set?.isChanged == true)
}

// The form of one of them: how it was opened, how it stands, and what lies over it.
@Serializable
data class OpenFix(
    val opened: WorkoutDraft,
    val draft: WorkoutDraft = opened,
    val set: OpenSet? = null,
    val picking: PickFor? = null,
) {
    val isChanged get() = draft != opened
}

// What another movement is chosen for: the set that is open, or every set of one.
@Serializable
sealed interface PickFor {
    @Serializable
    data object Set : PickFor

    @Serializable
    data class Movement(val id: String) : PickFor
}

@Stable
class NotTakenPages(kept: OpenNotTaken = OpenNotTaken()) {
    var open by mutableStateOf(kept)
        private set

    val isAnyOpen get() = open.isList || open.workout != null

    fun openList() {
        open = open.copy(isList = true)
    }

    fun openWorkout(id: String) {
        open = open.copy(workout = id)
    }

    fun askToDiscard(asks: Boolean) {
        open = open.copy(isDiscardAsked = asks)
    }

    fun fix(workout: NotTakenWorkout) {
        open = open.copy(fix = OpenFix(workout.draft()))
    }

    fun change(draft: WorkoutDraft) {
        changeFix { it.copy(draft = draft) }
    }

    fun openSet(set: DraftSet, number: Int) {
        changeFix { it.copy(set = OpenSet(set, number)) }
    }

    fun change(set: OpenSet) {
        changeFix { if (it.set == null) it else it.copy(set = set) }
    }

    // The set goes into the form with all that was typed, and leaves for good only with that.
    fun keepSet() {
        changeFix { fix -> fix.set?.left?.let { fix.copy(draft = fix.draft.with(it), set = null) } ?: fix }
    }

    fun deleteSet() {
        changeFix { fix -> fix.set?.let { fix.copy(draft = fix.draft.without(it.opened.id), set = null) } ?: fix }
    }

    fun closeSet() {
        changeFix { it.copy(set = null) }
    }

    fun pick(what: PickFor) {
        changeFix { it.copy(picking = what) }
    }

    fun choose(movement: String) {
        changeFix { fix ->
            when (val picking = fix.picking) {
                PickFor.Set -> fix.copy(set = fix.set?.copy(movement = movement), picking = null)
                is PickFor.Movement -> fix.copy(draft = fix.draft.swapping(picking.id, movement), picking = null)
                null -> fix
            }
        }
    }

    // What was sent or given up leaves no page of its own.
    fun closeWorkout(id: String) {
        if (open.workout == id) open = open.copy(workout = null, fix = null, isDiscardAsked = false)
    }

    fun closeList() {
        open = open.copy(isList = false)
    }

    // Down to the log, for something that is asked for from outside the app. Words that are typed stay.
    fun closePages() {
        if (!open.holdsWords) open = OpenNotTaken()
    }

    // The uppermost page alone, so that Back leads to the one it was opened from.
    fun goBack() {
        val fix = open.fix
        open = when {
            fix?.picking != null -> open.copy(fix = fix.copy(picking = null))
            fix != null -> open.copy(fix = null)
            open.workout != null -> open.copy(workout = null)
            else -> open.copy(isList = false)
        }
    }

    private fun changeFix(change: (OpenFix) -> OpenFix) {
        open = open.copy(fix = open.fix?.let(change))
    }

    companion object {
        // What an older version of the app has kept may have another shape. Then nothing is kept.
        val Saver = Saver<NotTakenPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenNotTaken.serializer(), pages.open) },
            restore = { kept ->
                try {
                    NotTakenPages(decodeFromSavedState(OpenNotTaken.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
