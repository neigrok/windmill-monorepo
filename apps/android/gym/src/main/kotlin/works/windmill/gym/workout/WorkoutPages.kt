package works.windmill.gym.workout

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.Serializable
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementDraft
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.SetTarget

// What lies over the room of a workout, from the lowest up, and all that was typed there. Android keeps it for an app it has
// ended, by these names.
@Serializable
data class OpenWorkout(
    // Whether this screen has seen what was open as it began. A workout that comes to be open later does not open itself.
    val hasLooked: Boolean = false,

    // The workout that was opened, which may be over by now, whether it is shown, and the movement in front.
    val workout: String? = null,
    val isShown: Boolean = false,
    val movement: String? = null,

    // The movement that the store last said the person is at. Where it says another one, a set was logged outside the app.
    val followed: String? = null,

    // What was changed on the rack, by the movement it is for.
    val racks: Map<String, RackDraft> = emptyMap(),
    val plan: PlanDraft? = null,
    val picking: Picking? = null,

    // A new movement that was begun while its picker is open, and left again.
    val begun: MovementDraft? = null,
    val form: MovementDraft? = null,
    val set: SetDraft? = null,
    val isListing: Boolean = false,

    // The workout that is being finished or was, and whether its plan goes to its routine.
    val finished: String? = null,
    val savesPlan: Boolean = false,

    // Whether the routine turned out to have changed as the plan was given to it.
    val hasRoutineChanged: Boolean = false,
)

enum class Picking { Next, Swap }

// The next set as a person has changed it. It is of that one set, and says nothing of the one after. Nothing in a field is
// no number.
@Serializable
data class RackDraft(val number: Int, val loadKg: Double?, val reps: Int?) {
    constructor(number: Int, lift: Lift) : this(number, lift.loadKg, lift.reps)

    val lift get() = if (loadKg == null || reps == null) null else Lift(loadKg, reps)
}

// A logged set as it is put right, beside how it stood.
@Serializable
data class SetDraft(
    val movement: String,
    val opened: LoggedSet,
    val loadKg: Double? = opened.lift.loadKg,
    val reps: Int? = opened.lift.reps,
    val note: String = opened.note,
) {
    val lift get() = if (loadKg == null || reps == null) null else Lift(loadKg, reps)
    val isChanged get() = lift != opened.lift || note != opened.note
}

// The sets that a movement aims at in this workout. A row is known by its key, which it keeps as others go.
@Serializable
data class PlanDraft(
    val movement: Movement,
    val opened: PlanLine,
    val rows: List<PlanRowDraft> = opened.sets.mapIndexed(::PlanRowDraft),
    val restSeconds: Int? = opened.restSeconds,
    val openRow: Int? = null,
) {
    val plan get() = PlanLine(opened.movement, rows.map { it.target }, restSeconds)
    val isChanged get() = plan != opened

    // One more is like the last there was, and opens.
    fun withRow(): PlanDraft {
        val key = (rows.maxOfOrNull { it.key } ?: -1) + 1
        val row = PlanRowDraft(key, rows.lastOrNull()?.target ?: SetTarget())
        return copy(rows = rows + row, openRow = key)
    }

    fun withTarget(key: Int, target: SetTarget) = copy(rows = rows.map { if (it.key == key) it.copy(target = target) else it })

    fun withoutRow(key: Int) = copy(rows = rows.filter { it.key != key }, openRow = openRow.takeIf { it != key })
}

@Serializable
data class PlanRowDraft(val key: Int, val target: SetTarget)

@Stable
class WorkoutPages(kept: OpenWorkout = OpenWorkout()) {
    var open by mutableStateOf(kept)
        private set

    // On the first look a workout under way is in front, unless its person has hidden it.
    fun look(workout: Workout?) {
        // Its page was opened while nobody could say whether there is one. Now it is read.
        val isAwaited = open.isShown && open.workout == null
        if (open.hasLooked && !isAwaited) return

        open = open.copy(hasLooked = true, isShown = open.isShown && !isAwaited)
        if (workout != null && !workout.place.isHidden && open.finished == null) openWorkout(workout)
    }

    // What was changed on its racks waits there for a workout that was only hidden.
    fun openWorkout(workout: Workout) {
        open = if (workout.id == open.workout) {
            open.copy(isShown = true)
        } else {
            OpenWorkout(
                hasLooked = true,
                workout = workout.id,
                isShown = true,
                movement = workout.place.movement ?: workout.movements.firstOrNull()?.id,
                followed = workout.place.movement,
            )
        }
    }

    // What could not be read has a page too, which offers to try again.
    fun showUnread() {
        open = open.copy(isShown = true)
    }

    fun turnTo(movement: String?) {
        open = open.copy(movement = movement, isListing = false)
    }

    // To where the walk has gone on by itself. Whatever lies over the rack stays.
    fun follow(movement: String?) {
        if (movement == open.followed) return

        open = open.copy(movement = movement ?: open.movement, followed = movement)
    }

    fun change(movement: String, rack: RackDraft?) {
        open = open.copy(racks = if (rack == null) open.racks - movement else open.racks + (movement to rack))
    }

    fun editPlan(movement: WorkoutMovement, set: Int? = null) {
        val draft = PlanDraft(movement.movement, movement.plan)
        open = open.copy(plan = draft.copy(openRow = set?.takeIf { it in draft.rows.indices }))
    }

    fun change(plan: PlanDraft) {
        if (open.plan != null) open = open.copy(plan = plan)
    }

    fun pick(picking: Picking) {
        open = open.copy(picking = picking, isListing = false)
    }

    fun editMovement(movement: Movement) {
        open = open.copy(form = MovementDraft(movement, kept = movement, line = 0, PlanLine(movement.id)), isListing = false)
    }

    // Whoever asks for no name, or for the one that was begun, finds that as it was left.
    fun createMovement(movement: Movement) {
        val begun = open.begun?.takeIf { movement.name.isEmpty() || movement.name == it.before.name || movement.name == it.name }
        open = open.copy(form = begun ?: MovementDraft(movement, kept = null, line = null, PlanLine(movement.id)))
    }

    fun change(form: MovementDraft) {
        if (open.form != null) open = open.copy(form = form)
    }

    fun fix(movement: String, set: LoggedSet) {
        open = open.copy(set = SetDraft(movement, set))
    }

    fun change(set: SetDraft) {
        if (open.set != null) open = open.copy(set = set)
    }

    fun list() {
        open = open.copy(isListing = true)
    }

    fun savePlan(saves: Boolean) {
        open = open.copy(savesPlan = saves)
    }

    // The receipt is owed from the tap on, so an app that is ended before the answer still shows it.
    fun finish() {
        open = open.copy(finished = open.workout)
    }

    fun unfinish() {
        open = open.copy(finished = null)
    }

    fun closeSet() {
        open = open.copy(set = null)
    }

    fun closeList() {
        open = open.copy(isListing = false)
    }

    fun closeForm() {
        open = open.copy(form = null, begun = open.form?.takeIf { it.isAdding } ?: open.begun)
    }

    fun closePicker() {
        open = open.copy(picking = null, begun = null)
    }

    fun closePlan() {
        open = open.copy(plan = null, picking = null, begun = null, form = null)
    }

    // What was done closes what it was asked from. `now` is the workout as that has left it.
    fun closeAfter(act: Act, workout: String, now: Workout?) {
        when (act) {
            is Act.Start -> if (now?.id == workout) openWorkout(now)
            // What was typed is of the set that is logged now, and of none that comes to have its number later.
            is Act.Log -> change(act.set.movement, rack = null)
            is Act.Fix, is Act.Delete -> closeSet()
            is Act.Change -> closePlan()
            is Act.Swap -> showAlone(act.to.id)
            is Act.Add -> showAlone(act.movement.id)
            is Act.Remove -> {
                closePlan()
                if (open.movement == act.movement) open = open.copy(movement = now?.place?.movement)
            }
            is Act.Move -> Unit
            is Act.KeepMovement -> closeForm()
            Act.Finish -> open = open.copy(finished = workout)
            Act.Discard, is Act.SaveToRoutine -> close()
        }
    }

    // A refusal takes away what can never be kept as it stands. Everything else waits for a second try.
    fun closeAfter(act: Act, why: WorkoutRefusal, now: Workout?) {
        if (act == Act.Finish) unfinish()

        when (why) {
            WorkoutRefusal.AlreadyOpen -> now?.let(::openWorkout)
            WorkoutRefusal.SetChanged -> if (act is Act.Log) change(act.set.movement, rack = null) else closeSet()
            WorkoutRefusal.SetGone -> closeSet()
            WorkoutRefusal.MovementLogged, WorkoutRefusal.PlanChanged -> closePlan()
            WorkoutRefusal.NoLongerOpen -> showAlone(open.movement)
            WorkoutRefusal.RoutineChanged -> open = open.copy(savesPlan = false, hasRoutineChanged = true)
            WorkoutRefusal.Lift,
            WorkoutRefusal.LoadUnderZero,
            WorkoutRefusal.Note,
            WorkoutRefusal.Targets,
            WorkoutRefusal.TooManyMovements,
            WorkoutRefusal.MovementName,
            WorkoutRefusal.RoutineGone,
            WorkoutRefusal.Other,
            -> Unit
        }
    }

    private fun showAlone(movement: String?) {
        open = open.copy(movement = movement, plan = null, picking = null, begun = null, form = null, set = null, isListing = false)
    }

    fun hide() {
        open = open.copy(isShown = false, isListing = false)
    }

    fun close() {
        open = OpenWorkout(hasLooked = true)
    }

    companion object {
        // What an older version of the app has kept may have another shape. Then nothing is kept.
        val Saver = Saver<WorkoutPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenWorkout.serializer(), pages.open) },
            restore = { kept ->
                try {
                    WorkoutPages(decodeFromSavedState(OpenWorkout.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
