package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.gym.RefusedChange
import works.windmill.gym.log.History
import works.windmill.gym.log.Log
import works.windmill.gym.nottaken.NotTakenAct
import works.windmill.gym.nottaken.NotTakenWorkout
import works.windmill.gym.nottaken.WhyNotTaken
import works.windmill.gym.nottaken.WorkoutDraft
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Receipt
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutRefusal

// Where the gym is kept.
interface GymStore {
    // None where it could not be read.
    suspend fun read(): GymMoment?

    suspend fun receipt(workout: String): AskedReceipt
}

// The gym as it stood when it was read, its program, its workout and its log at one moment. After a write another one is read.
interface GymMoment {
    val program: Program
    val workout: WorkoutMoment
    val log: LogMoment

    val notTaken: NotTakenMoment

    // The one that was trained last, or the first there is. None without a routine.
    val routineAtHand: Routine?

    // What the account did not take, and nobody has closed.
    val refused: RefusedChange?

    suspend fun newRoutineId(): String?

    suspend fun newMovementId(): String?

    suspend fun save(save: RoutineSave): GymEnd<Refusal>

    suspend fun delete(routine: String): GymEnd<Refusal>

    // What it tells is told no more.
    suspend fun closeRefused(): GymEnd<Refusal>
}

// The workout that is under way in it. Where `isRead` is false nobody can say whether one is.
interface WorkoutMoment {
    val open: Workout?
    val isRead: Boolean

    suspend fun start(routine: String?): GymEnd<WorkoutRefusal>

    suspend fun log(workout: String, set: NewSet, movesOn: Boolean): GymEnd<WorkoutRefusal>

    suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String): GymEnd<WorkoutRefusal>

    suspend fun delete(workout: String, set: String): GymEnd<WorkoutRefusal>

    suspend fun change(workout: String, opened: PlanLine, plan: PlanLine): GymEnd<WorkoutRefusal>

    suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean): GymEnd<WorkoutRefusal>

    suspend fun add(workout: String, movement: Movement, isNew: Boolean): GymEnd<WorkoutRefusal>

    suspend fun remove(workout: String, movement: String): GymEnd<WorkoutRefusal>

    suspend fun move(workout: String, movement: String, to: Int): GymEnd<WorkoutRefusal>

    suspend fun keepMovement(change: MovementChange): GymEnd<WorkoutRefusal>

    suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?): GymEnd<WorkoutRefusal>

    suspend fun finish(workout: String): GymEnd<WorkoutRefusal>

    suspend fun discard(workout: String): GymEnd<WorkoutRefusal>

    suspend fun saveToRoutine(workout: String): GymEnd<WorkoutRefusal>
}

// The workouts that are over in it, and the weigh-ins. A set of one of those is put right by the same acts as an open one's.
interface LogMoment : Log {
    suspend fun weigh(day: LocalDate, kg: Double): GymEnd<WorkoutRefusal>

    suspend fun deleteWeighIn(day: LocalDate): GymEnd<WorkoutRefusal>
}

// The workouts in it that the account has not taken.
interface NotTakenMoment {
    val workouts: List<NotTakenWorkout>

    // What the account would refuse one for once it is mended so, none where the phone sees nothing.
    fun trouble(draft: WorkoutDraft): WhyNotTaken?

    suspend fun perform(workout: String, act: NotTakenAct): GymEnd<WorkoutRefusal>
}

// What shows of the gym outside the app: a notification, a tile, a shortcut.
interface GymOutside {
    suspend fun show(gym: GymMoment)
}

sealed interface AskedReceipt {
    data class Told(val receipt: Receipt) : AskedReceipt

    // The workout is still open, or there is none.
    data object NoneEnded : AskedReceipt

    data object Unread : AskedReceipt
}

sealed interface GymEnd<out Why> {
    // Where it is known whether it was written.
    sealed interface Known<out Why> : GymEnd<Why>

    data object Done : Known<Nothing>

    data class Refused<Why>(val why: Why) : Known<Why>

    data object NotWritten : Known<Nothing>

    data object NotKnown : GymEnd<Nothing>
}

// The newest moment of the gym that was read. The program, the workout and the log all stand on it, so no screen shows two,
// and what is outside the app follows it.
class NewestGym(private val store: GymStore, private val outside: GymOutside) {
    var moment by mutableStateOf<GymMoment?>(null)
        private set

    // Something was written since, and could not be read.
    private var isBehind by mutableStateOf(false)

    // One write waits for the other, and stands on what that has left.
    private val writing = Mutex()

    val isWorkoutRead get() = !isBehind && moment?.workout?.isRead == true
    val workout get() = if (isWorkoutRead) moment?.workout?.open else null
    val log: Log get() = moment?.log?.takeIf { !isBehind } ?: UnreadLog

    suspend fun read(): Boolean {
        val read = store.read() ?: return false
        moment = read
        isBehind = false
        outside.show(read)

        return true
    }

    // Not beside a write, which reads what it has left itself.
    suspend fun readAgain() = writing.withLock { read() }

    suspend fun receipt(workout: String) = store.receipt(workout)

    // Where it is not known whether it was written, what stands afterwards tells.
    suspend fun <Why> write(
        write: suspend (GymMoment) -> GymEnd<Why>,
        stands: suspend (before: GymMoment, now: GymMoment) -> Boolean,
    ): GymEnd.Known<Why> = writing.withLock {
        val before = moment ?: return GymEnd.NotWritten

        when (val end = write(before)) {
            GymEnd.NotWritten -> GymEnd.NotWritten
            GymEnd.Done -> {
                isBehind = !read()
                GymEnd.Done
            }
            // What refused it stands in the store, and maybe not in this moment.
            is GymEnd.Refused -> {
                read()
                end
            }
            GymEnd.NotKnown -> {
                isBehind = !read()
                if (!isBehind && stands(before, checkNotNull(moment))) GymEnd.Done else GymEnd.NotWritten
            }
        }
    }
}

// What was written last is not in the log that was read, so there is none to show.
private object UnreadLog : Log {
    override suspend fun read(): History? = null
}
