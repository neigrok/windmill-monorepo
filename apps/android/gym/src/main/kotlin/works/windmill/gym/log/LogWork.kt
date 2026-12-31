package works.windmill.gym.log

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.WorkoutRefusal

// What a person does to the log.
sealed interface LogAct {
    data class Weigh(val day: LocalDate, val kg: Double) : LogAct

    data class DeleteWeighIn(val day: LocalDate) : LogAct

    data class Discard(val workout: String) : LogAct

    data class Fix(val workout: String, val opened: LoggedSet, val lift: Lift, val note: String) : LogAct

    data class DeleteSet(val workout: String, val set: String) : LogAct

    data class KeepMovement(val change: MovementChange) : LogAct
}

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class LogWork(val store: LogStore, private val scope: CoroutineScope) {
    // One act at a time.
    var underWay by mutableStateOf<LogAct?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    fun perform(act: LogAct) {
        if (underWay != null) return

        answer = null
        underWay = act
        scope.launch {
            val end = when (act) {
                is LogAct.Weigh -> store.weigh(act.day, act.kg)
                is LogAct.DeleteWeighIn -> store.deleteWeighIn(act.day)
                is LogAct.Discard -> store.discard(act.workout)
                is LogAct.Fix -> store.fix(act.workout, act.opened, act.lift, act.note)
                is LogAct.DeleteSet -> store.deleteSet(act.workout, act.set)
                is LogAct.KeepMovement -> store.keepMovement(act.change)
            }
            underWay = null
            answer = Answer(act, end)
        }
    }

    // What no store has to be asked for: nothing stands in a field.
    fun refuse(act: LogAct, why: WorkoutRefusal) {
        if (underWay == null) answer = Answer(act, LogEnd.Refused(why))
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    // Two that say the same are two, and each is heard, so this is no data class.
    class Answer(val act: LogAct, val end: LogEnd)
}
