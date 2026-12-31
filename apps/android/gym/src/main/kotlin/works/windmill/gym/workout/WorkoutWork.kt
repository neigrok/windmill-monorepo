package works.windmill.gym.workout

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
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

    // The last thing on a receipt. Once it is done the person goes where they were going.
    data class SaveToRoutine(val leadsTo: AfterReceipt) : Within
}

// Where a receipt leads: to its workout in the log, or to Coach with a question about it.
enum class AfterReceipt { Log, Coach }

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class WorkoutWork(val store: WorkoutStore, private val scope: CoroutineScope) {
    // One act at a time: a second tap on Log set logs no second set.
    var underWay by mutableStateOf<Act?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    private var untold: Told? = null

    // Whether the store has yet to hear where the person is.
    var isTelling by mutableStateOf(false)
        private set

    fun start(routine: String?) = run(Act.Start(routine)) { store.start(routine) }

    fun perform(act: Act.Within, workout: String) = run(act) {
        when (act) {
            is Act.Log -> store.log(workout, act.set, movesOn = false)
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
            is Act.SaveToRoutine -> store.saveToRoutine(workout)
        }
    }

    // Of what is passed on the way, by a finger that turns the pages or holds a key, only the last is worth keeping.
    fun tell(workout: String, place: Place, dialled: NewSet?) {
        untold = Told(workout, place, dialled)
        if (isTelling) return

        isTelling = true
        scope.launch {
            while (true) {
                delay(Settles)
                val last = untold ?: break
                untold = null
                store.keepPlace(last.workout, last.place, last.dialled)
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

    // Two that say the same are two, and each is heard, so this is no data class.
    class Answer(val act: Act, val outcome: Outcome)

    private class Told(val workout: String, val place: Place, val dialled: NewSet?)

    private companion object {
        val Settles = 300.milliseconds
    }
}
