package works.windmill.gym.workout

import java.time.Instant
import java.time.LocalDate
import kotlinx.serialization.Serializable
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.SetTarget

// The workout that is under way, as one moment shows it. It never changes, so a page that reads it is of one piece.
data class Workout(
    val id: String,

    // The routine it was started from, by the name it had then. None is a free workout.
    val routine: String?,
    val startedAt: Instant,

    // When the last set of any movement was logged.
    val lastSetAt: Instant?,

    // When it closes by itself, unless something is done in it before.
    val closesAt: Instant,

    // In the order a person walks through them.
    val movements: List<WorkoutMovement>,
    val place: Place,
) {
    val countOfSets get() = movements.sumOf { it.logged.size }

    fun movement(id: String?): WorkoutMovement? = movements.find { it.id == id }
}

// Where a person was in it last: the movement in front, and whether they had hidden the workout.
data class Place(val movement: String?, val isHidden: Boolean)

data class WorkoutMovement(
    val movement: Movement,
    val logged: List<LoggedSet>,

    // The sets still to come, of which the first is the one to be logged now. There is always one: past the plan it is open.
    val ahead: List<SetAhead>,

    // How many sets its plan has, or none where it is open, and whether all of them are logged.
    val plannedSets: Int?,
    val isDone: Boolean,

    // How long to rest after a set of it, where anything says so.
    val restSeconds: Int?,

    // What the rack shows for the set to be logged now: as its person left it, or as the plan and the last time say.
    val offer: Lift,

    // Its plan in this workout, and whether that may still change and the movement be swapped or taken out.
    val plan: PlanLine,
    val mayChange: Boolean,
) {
    val id get() = movement.id
    val current get() = ahead.first()
}

@Serializable
data class Lift(val loadKg: Double, val reps: Int)

// `isSent` is false while it still waits for its person's account.
@Serializable
data class LoggedSet(val id: String, val number: Int, val lift: Lift, val note: String = "", val isSent: Boolean = true)

data class SetAhead(val number: Int, val aim: Aim?)

// Without reps as many as one can.
data class Aim(val load: AimedLoad, val reps: Int?)

sealed interface AimedLoad {
    data class Known(val kg: Double) : AimedLoad

    // Nobody has planned one, and there is no last time to take it from.
    data object FirstTime : AimedLoad

    // Last time's, where nobody can say what that was.
    data object Unread : AimedLoad
}

// What a person logs, for the set that they saw waiting. The store refuses it where another one waits by now.
@Serializable
data class NewSet(val movement: String, val number: Int, val lift: Lift)

// A key beside the load: by how much it changes it, and what the load is then.
data class LoadStep(val byKg: Double, val toKg: Double)

data class WorkoutLimits(val reps: Int, val noteBytes: Int)

// What a workout holds to be right. The rules are the library's, and no screen has one of its own.
interface WorkoutRules {
    val limits: WorkoutLimits

    // The time that the instants of a workout are measured by.
    fun now(): Instant

    // The keys of the ladder from this load, from the most taken off to the most put on.
    fun loadSteps(loadKg: Double): List<LoadStep>
}

// Where the workout is kept. By the time an act answers, what it made is in the snapshot. Each one names the workout it is
// about, so that one meant for a workout that is over by now changes nothing.
interface WorkoutStore : WorkoutRules {
    // From a routine, or from nothing. The workout it made is its answer.
    suspend fun start(routine: String?): Outcome

    // Where nobody sees the rack the walk goes on by itself, once its movement has every set it was to have.
    suspend fun log(workout: String, set: NewSet, movesOn: Boolean): Outcome

    // `opened` is the set as the person saw it.
    suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String): Outcome

    // Whether the set is gone now. One that was gone already is.
    suspend fun delete(workout: String, set: String): Outcome

    // The sets that a movement aims at in this workout, and its rest, beside the plan that was opened.
    suspend fun change(workout: String, opened: PlanLine, plan: PlanLine): Outcome

    // Puts another movement in the place of one, with the plan as it was changed on the way. One that is new is made with it:
    // both are kept, or nothing is.
    suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean): Outcome

    // At the end of the walk. One that is new is made with it.
    suspend fun add(workout: String, movement: Movement, isNew: Boolean): Outcome

    suspend fun remove(workout: String, movement: String): Outcome

    suspend fun move(workout: String, movement: String, to: Int): Outcome

    // A movement's name and equipment, everywhere.
    suspend fun keepMovement(workout: String, change: MovementChange): Outcome

    // Told as it happens, with the set that waits there where the person has changed it: for the next start of the app, and
    // for whatever shows the workout outside it. Nobody waits for it.
    suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?)

    suspend fun finish(workout: String): Outcome

    suspend fun discard(workout: String): Outcome

    // What a finished workout came to, or nothing where it cannot be read.
    suspend fun receipt(workout: String): Receipt?

    // Makes the plan of a finished workout its routine's.
    suspend fun saveToRoutine(workout: String): Outcome

    // Reads once more what could not be read.
    suspend fun readAgain()
}

sealed interface Outcome {
    // The workout that it was made in.
    data class Made(val workout: String) : Outcome

    data class Refused(val why: WorkoutRefusal) : Outcome

    data object NotWritten : Outcome
}

enum class WorkoutRefusal {
    // The load or the reps are none that can be logged, or the note is too long.
    Lift, LoadUnderZero, Note,

    // Another set waits by now than the one that was seen.
    SetChanged,
    SetGone,

    // A set was logged for the movement, so its plan and its place stay.
    MovementLogged,

    // The plan changed elsewhere since it was opened.
    PlanChanged,
    Targets, TooManyMovements, MovementName,

    // Another workout is open.
    AlreadyOpen,
    NoLongerOpen,
    RoutineGone, RoutineChanged,
    Other,
}

// What a workout came to, said once it is finished.
data class Receipt(
    val workout: String,

    // The name of the routine as it is now, or as it was then where it is gone.
    val routine: String?,
    val endedEarly: Boolean,

    // Each of them only where it is known.
    val minutes: Int?,
    val countOfSets: Int,
    val volumeKg: Double?,
    val record: Record?,
    val lines: List<ReceiptLine>,
    val saving: Saving,

    // Whether there is no other workout in the log.
    val isFirst: Boolean,
)

// The one best that it passed, of a movement by its name, beside the best before it: a load, or reps where `lift` is a record of those.
data class Record(
    val kind: RecordKind,
    val movement: String,
    val lift: Lift,
    val value: Double,
    val before: Double,
    val beforeOn: LocalDate,
)

// Estimated for one rep, the heaviest load, and the most reps with this load.
enum class RecordKind { OneRepMax, Heaviest, RepsAtLoad }

// A movement by its name, the sets it was lifted in, none where it was not begun, and what was other than the plan.
data class ReceiptLine(
    val movement: String,
    val lifted: List<Lift>,
    val changes: List<PlanChange> = emptyList(),
    val comparison: Comparison? = null,
)

// How the workout's plan differs from the one it began with.
sealed interface PlanChange {
    data object Added : PlanChange

    data object Removed : PlanChange

    data object Moved : PlanChange

    // One set by its number, where the count stayed.
    data class OneSet(val number: Int, val before: SetTarget, val after: SetTarget) : PlanChange

    data class AllSets(val before: List<SetTarget>, val after: List<SetTarget>) : PlanChange

    data class Rest(val before: Int?, val after: Int?) : PlanChange
}

sealed interface Comparison {
    // The plan that it fell short of.
    data class Planned(val sets: List<SetTarget>) : Comparison

    data class LastTime(val sets: List<Lift>) : Comparison
}

// Whether the plan can become the routine's, or the routine has changed since, or there is nothing to say.
enum class Saving { Offered, RoutineChanged, None }
