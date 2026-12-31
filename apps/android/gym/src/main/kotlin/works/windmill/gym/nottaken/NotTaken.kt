package works.windmill.gym.nottaken

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.gym.log.LogEnd
import works.windmill.gym.routines.Movement
import works.windmill.gym.workout.LoggedSet

// The workouts that the account has not taken, the newest first. This phone alone has them, and nothing else shows them.
class NotTaken(
    val workouts: List<NotTakenWorkout>,

    // What the account would refuse one for once it is mended so, none where the phone sees nothing.
    val trouble: (WorkoutDraft) -> WhyNotTaken?,
    val work: NotTakenWork,
) {
    fun find(id: String): NotTakenWorkout? = workouts.find { it.id == id }
}

data class NotTakenWorkout(
    val id: String,

    // None where it followed no routine.
    val name: String?,

    // The routine it began from.
    val routine: String?,
    val startedAt: Instant,

    // None while it is open.
    val finishedAt: Instant?,

    // Whether these are only sets that missed their workout, which has times of its own in the log.
    val isOnlySets: Boolean,

    // None where one of its sets cannot be weighed.
    val volumeKg: Double?,
    val why: WhyNotTaken,

    // None where nothing is left but to discard it, or where the phone has yet to hear what became of its workout.
    val remedy: Remedy?,
    val movements: List<NotTakenMovement>,
) {
    val sets get() = movements.flatMap { it.sets }

    // As a form opens it. One that is open ends with its last set.
    fun draft() = WorkoutDraft(
        workout = id,
        routine = routine,
        isOnlySets = isOnlySets,
        startedMs = startedAt.toEpochMilli(),
        finishedMs = (finishedAt ?: sets.maxOf { it.doneAt }).toEpochMilli(),
        sets = movements.flatMap { movement -> movement.sets.map { DraftSet(it.set.id, movement.id, it.set.lift, it.set.note, it.doneAt.toEpochMilli()) } },
    )
}

// Without a movement the gym no longer has it.
data class NotTakenMovement(val id: String, val movement: Movement?, val sets: List<NotTakenSet>)

data class NotTakenSet(val set: LoggedSet, val doneAt: Instant)

sealed interface WhyNotTaken {
    data object AccountWorkoutOpen : WhyNotTaken

    data object Overlap : WhyNotTaken

    // Its times do not line up. The sets are those that were done outside of it.
    data class Undated(val outside: Set<String>) : WhyNotTaken

    data class TooManySets(val excess: Int) : WhyNotTaken

    data object MovementGone : WhyNotTaken

    data object SetsMissed : WhyNotTaken

    data object WorkoutDiscarded : WhyNotTaken

    data object ThereAlready : WhyNotTaken

    // What stood in its way is gone.
    data object Waits : WhyNotTaken

    // A load that its movement does not take. A form alone can come to it, by another movement.
    data object LoadUnderZero : WhyNotTaken

    // The code is the account's own word for it. None where the form itself is at fault.
    data class Other(val code: String?) : WhyNotTaken
}

// What a person does first about it.
enum class Remedy { KeepAsFinished, Fix, Retry }

sealed interface NotTakenAct {
    data object Retry : NotTakenAct

    data object KeepAsFinished : NotTakenAct

    data class Fix(val draft: WorkoutDraft) : NotTakenAct

    data object Discard : NotTakenAct
}

// Where these workouts are kept. By the time an act answers, what it made is in the newest moment.
interface NotTakenStore {
    suspend fun perform(workout: String, act: NotTakenAct): LogEnd
}

// What a person asks for one of them, from the tap to its answer. It outlives the screen, and lives on the main thread.
class NotTakenWork(private val store: NotTakenStore, private val scope: CoroutineScope) {
    // One act at a time.
    var underWay by mutableStateOf<Asked?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    fun perform(workout: String, act: NotTakenAct) {
        if (underWay != null) return

        val asked = Asked(workout, act)
        answer = null
        underWay = asked
        scope.launch {
            val end = store.perform(workout, act)
            underWay = null
            answer = Answer(asked, end)
        }
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    data class Asked(val workout: String, val act: NotTakenAct)

    // Two that say the same are two, and each is heard, so this is no data class.
    class Answer(val asked: Asked, val end: LogEnd)
}
