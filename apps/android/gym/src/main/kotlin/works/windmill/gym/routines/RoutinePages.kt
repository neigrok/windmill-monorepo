package works.windmill.gym.routines

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.Serializable

// What lies over the gym's list of routines, from the lowest up, and all that was typed there. Android keeps it for an app
// it has ended, by these names.
@Serializable
data class OpenPages(
    val routine: String? = null,
    val draft: RoutineDraft? = null,
    val isPicking: Boolean = false,
    val form: MovementDraft? = null,
) {
    val holdsWords get() = draft?.isChanged == true || form?.isChanged == true
}

@Stable
class RoutinePages(kept: OpenPages = OpenPages()) {
    var open by mutableStateOf(kept)
        private set

    fun openRoutine(id: String) {
        open = OpenPages(routine = id)
    }

    fun edit(routine: Routine) {
        open = open.copy(draft = RoutineDraft(routine.id, routine))
    }

    fun create(id: String) {
        open = OpenPages(draft = RoutineDraft(id, opened = null))
    }

    fun change(draft: RoutineDraft) {
        if (open.draft != null) open = open.copy(draft = draft)
    }

    fun pick() {
        open = open.copy(isPicking = true)
    }

    fun change(form: MovementDraft) {
        if (open.form != null) open = open.copy(form = form)
    }

    // The form over a line of the routine, or over a movement that is being added to it.
    fun openForm(movement: Movement, line: Int?) {
        val draft = open.draft ?: return
        val change = draft.changes[movement.id]
        val plan = line?.let(draft.lines::get) ?: PlanLine(movement.id)

        open = open.copy(form = MovementDraft(movement, if (change == null) movement else change.opened, line, plan))
    }

    val isAnyOpen get() = open != OpenPages()

    // A movement that nobody has made yet begins with a bar.
    fun createMovement(id: String, name: String) {
        val movement = Movement(id, name, Equipment.Barbell)
        open = open.copy(form = MovementDraft(movement, kept = null, line = null, PlanLine(id)))
    }

    fun stageMovement() {
        val form = open.form ?: return
        val draft = open.draft ?: return
        open = open.copy(draft = draft.with(form), isPicking = false, form = null)
    }

    fun closeForm() {
        open = open.copy(form = null)
    }

    fun closePicker() {
        open = open.copy(isPicking = false)
    }

    // Over the routine where it was opened from there, and over the list where not.
    fun closeEditor() {
        open = OpenPages(routine = open.routine)
    }

    // What was saved is in sight, a new routine too.
    fun closeSaved() {
        val saved = open.draft ?: return
        open = OpenPages(routine = saved.id)
    }

    // Down to the list, for something that is asked for from outside the app. Words that are typed stay.
    fun closePages() {
        if (!open.holdsWords) closeAll()
    }

    fun closeAll() {
        open = OpenPages()
    }

    companion object {
        // What an older version of the app has kept may have another shape. Then nothing is kept.
        val Saver = Saver<RoutinePages, SavedState>(
            save = { pages -> encodeToSavedState(OpenPages.serializer(), pages.open) },
            restore = { kept ->
                try {
                    RoutinePages(decodeFromSavedState(OpenPages.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
