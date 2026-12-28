package works.windmill.gym.workout

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine

// What a person does to a workout.
sealed interface Act {
    data class Start(val routine: String?) : Act

    // In a workout that is open, or in one that was finished just now.
    sealed interface Within : Act

    data class Log(val set: NewSet) : Within

    data class Fix(val opened: LoggedSet, val lift: Lift, val note: String) : Within

    data class Delete(val set: String) : Within

    data class Change(val opened: PlanLine, val plan: PlanLine) : Within

    data class Swap(val opened: PlanLine, val plan: PlanLine, val to: Movement, val isNew: Boolean) : Within

    data class Add(val movement: Movement, val isNew: Boolean) : Within

    data class Remove(val movement: String) : Within

    data class Move(val movement: String, val to: Int) : Within

    data class KeepMovement(val change: MovementChange) : Within

    data object Finish : Within

    data object Discard : Within

    data object SaveToRoutine : Within
}

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class WorkoutWork(val store: WorkoutStore, private val scope: CoroutineScope) {
    // One act at a time: a second tap on Log set logs no second set.
    var underWay by mutableStateOf<Act?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    private var untold: Pair<String, Place>? = null
    private var isTelling = false

    fun start(routine: String?) = run(Act.Start(routine)) { store.start(routine) }

    fun perform(act: Act.Within, workout: String) = run(act) {
        when (act) {
            is Act.Log -> store.log(workout, act.set)
            is Act.Fix -> store.fix(workout, act.opened, act.lift, act.note)
            is Act.Delete -> store.delete(workout, act.set)
            is Act.Change -> store.change(workout, act.opened, act.plan)
            is Act.Swap -> store.swap(workout, act.opened, act.plan, act.to, act.isNew)
            is Act.Add -> store.add(workout, act.movement, act.isNew)
            is Act.Remove -> store.remove(workout, act.movement)
            is Act.Move -> store.move(workout, act.movement, act.to)
            is Act.KeepMovement -> store.keepMovement(workout, act.change)
            Act.Finish -> store.finish(workout)
            Act.Discard -> store.discard(workout)
            Act.SaveToRoutine -> store.saveToRoutine(workout)
        }
    }

    // Of several places passed on the way only the last is worth keeping.
    fun tell(workout: String, place: Place) {
        untold = workout to place
        if (isTelling) return

        isTelling = true
        scope.launch {
            while (true) {
                val (where, last) = untold ?: break
                untold = null
                store.keepPlace(where, last)
            }
            isTelling = false
        }
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    // What no store has to be asked for: nothing stands in a field.
    fun refuse(act: Act, why: WorkoutRefusal) {
        if (underWay == null) answer = Answer(act, Outcome.Refused(why))
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    private fun run(act: Act, ask: suspend () -> Outcome) {
        if (underWay != null) return

        answer = null
        underWay = act
        scope.launch {
            val outcome = ask()
            underWay = null
            answer = Answer(act, outcome)
        }
    }

    data class Answer(val act: Act, val outcome: Outcome)
}
