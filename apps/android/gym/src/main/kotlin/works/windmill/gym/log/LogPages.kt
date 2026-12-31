package works.windmill.gym.log

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import java.time.LocalDate
import kotlinx.serialization.Serializable
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementDraft
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.SetDraft
import works.windmill.gym.workout.WorkoutRefusal

// What lies over the log, from the lowest up, and all that was typed there. Android keeps it for an app it has ended, by
// these names.
@Serializable
data class OpenLog(
    // How many pages of the log are shown.
    val pages: Int = 1,
    val workout: String? = null,
    val isBodyweight: Boolean = false,
    val bodyweightWindow: ChartWindow = ChartWindow.Recent,
    val record: OpenRecord? = null,
    val form: MovementDraft? = null,
    val set: SetDraft? = null,
    val weighIn: WeighInDraft? = null,
    val question: LogQuestion? = null,

    // Whether the person has closed the line which says that the log is still on its way.
    val isWaitKnown: Boolean = false,
) {
    val holdsWords get() = set?.isChanged == true || form?.isChanged == true || weighIn?.isChanged == true
}

// `marked` is the workout whose best led here. Until a person chooses a window, it is the one that shows that.
@Serializable
data class OpenRecord(val movement: String, val marked: String? = null, val window: ChartWindow? = null) {
    fun shownWindow(recent: MovementRecord): ChartWindow {
        if (window != null) return window

        val isRecent = marked == null || recent.strength?.estimates.orEmpty().any { it.workout == marked }
        return if (isRecent) ChartWindow.Recent else ChartWindow.All
    }
}

// A weight as it is typed, for a day by its text. One that is put right has the weight that it had, and keeps its day.
@Serializable
data class WeighInDraft(val day: String, val openedKg: Double? = null, val typed: String = "", val opened: String = typed) {
    val date: LocalDate get() = LocalDate.parse(day)
    val isNew get() = openedKg == null
    val isChanged get() = typed != opened
}

// What is asked before something is gone for good.
@Serializable
sealed interface LogQuestion {
    @Serializable
    data class Discard(val workout: String, val countOfSets: Int) : LogQuestion

    @Serializable
    data class DeleteWeighIn(val day: String, val kg: Double) : LogQuestion {
        val date: LocalDate get() = LocalDate.parse(day)
    }

    @Serializable
    data class DeleteSet(val workout: String, val set: String, val number: Int, val movement: String, val lift: Lift) : LogQuestion
}

@Stable
class LogPages(kept: OpenLog = OpenLog()) {
    var open by mutableStateOf(kept)
        private set

    val isAnyOpen get() = open.workout != null || open.isBodyweight || open.record != null

    fun knowWait(isKnown: Boolean) {
        open = open.copy(isWaitKnown = isKnown)
    }

    fun showOlder() {
        open = open.copy(pages = open.pages + 1)
    }

    fun openWorkout(id: String) {
        open = open.copy(workout = id)
    }

    fun openBodyweight() {
        open = open.copy(isBodyweight = true, bodyweightWindow = ChartWindow.Recent)
    }

    fun openRecord(movement: String, marked: String? = null) {
        open = open.copy(record = OpenRecord(movement, marked))
    }

    fun turnRecord(window: ChartWindow) {
        open = open.copy(record = open.record?.copy(window = window))
    }

    fun turnBodyweight(window: ChartWindow) {
        open = open.copy(bodyweightWindow = window)
    }

    fun editMovement(movement: Movement) {
        open = open.copy(form = MovementDraft(movement, kept = movement, line = 0, PlanLine(movement.id)))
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

    fun weighIn(today: LocalDate) {
        open = open.copy(weighIn = WeighInDraft("$today"))
    }

    fun correct(weight: DayWeight, typed: String) {
        open = open.copy(weighIn = WeighInDraft("${weight.day}", weight.kg, typed))
    }

    fun change(weighIn: WeighInDraft) {
        if (open.weighIn != null) open = open.copy(weighIn = weighIn)
    }

    fun ask(question: LogQuestion) {
        open = open.copy(question = question)
    }

    fun closeQuestion() {
        open = open.copy(question = null)
    }

    fun closeSet() {
        open = open.copy(set = null)
    }

    fun closeWeighIn() {
        open = open.copy(weighIn = null)
    }

    fun closeForm() {
        open = open.copy(form = null)
    }

    // The uppermost page alone, so that Back leads to the one it was opened from.
    fun goBack() {
        open = when {
            open.form != null -> open.copy(form = null)
            open.record != null -> open.copy(record = null)
            else -> open.copy(workout = null, isBodyweight = false, set = null)
        }
    }

    // Down to the log, for something that is asked for from outside the app. Words that are typed stay, with what lies
    // under them.
    fun closePages() {
        if (!open.holdsWords) open = OpenLog(pages = open.pages, isWaitKnown = open.isWaitKnown)
    }

    // What was done closes what it was asked from.
    fun closeAfter(act: LogAct) {
        when (act) {
            is LogAct.Weigh, is LogAct.DeleteWeighIn -> closeWeighIn()
            is LogAct.Fix, is LogAct.DeleteSet -> closeSet()
            is LogAct.KeepMovement -> closeForm()
            is LogAct.Discard -> if (open.workout == act.workout) open = open.copy(workout = null, set = null)
        }
    }

    // A refusal takes away what can never be kept as it stands. Everything else waits for a second try.
    fun closeAfter(why: WorkoutRefusal) {
        when (why) {
            WorkoutRefusal.SetChanged, WorkoutRefusal.SetGone, WorkoutRefusal.NoLongerOpen -> closeSet()
            WorkoutRefusal.PlanChanged -> closeForm()
            WorkoutRefusal.Lift,
            WorkoutRefusal.LoadUnderZero,
            WorkoutRefusal.Note,
            WorkoutRefusal.MovementLogged,
            WorkoutRefusal.Targets,
            WorkoutRefusal.TooManyMovements,
            WorkoutRefusal.MovementName,
            WorkoutRefusal.AlreadyOpen,
            WorkoutRefusal.RoutineGone,
            WorkoutRefusal.RoutineChanged,
            WorkoutRefusal.Other,
            -> Unit
        }
    }

    companion object {
        // What an older version of the app has kept may have another shape. Then nothing is kept.
        val Saver = Saver<LogPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenLog.serializer(), pages.open) },
            restore = { kept ->
                try {
                    LogPages(decodeFromSavedState(OpenLog.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
