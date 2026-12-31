package works.windmill.gym.routines

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import kotlinx.serialization.Serializable

// What a person trains: their routines, and every movement they can put into one. It never changes, so a list that reads
// it shows one moment.
interface Program {
    // Whether all of it is here. Until then nobody can say that there is no routine, or no movement by some name.
    val isWhole: Boolean

    // How much its log can tell: the trainings of a routine, the foremost movements and the last sets.
    val logReach: LogReach

    // The day it was read on, where the phone is.
    val today: LocalDate

    // In the order a list shows them: the one trained last first, once the whole log is here.
    val routines: List<Routine>

    fun lastTrained(routine: String): LastTrained

    // Its latest workouts that are over, the newest first. None until the whole log is here.
    fun trainings(routine: String): List<Training>

    // Every movement by its name.
    val movements: List<Movement>

    // The few that a person trains most, to stand before the others. None until the log can tell.
    val foremost: List<Movement>

    fun movement(id: String): Movement?

    // None where it was never lifted, and until the whole log is here. Where only the first of the gym was read, a movement
    // of the workout that is open has one all the same.
    fun lastSet(movement: String): LastSet?

    // The movements that go by these words or went by them once.
    fun search(words: String): List<Movement>
}

// How much of the log a program was read with. Until that is all of it, nobody may say that there is none.
enum class LogReach {
    // It is read next, and what it tells keeps its place empty until then.
    NotReadYet,

    // More is still to come from the account, or a record of it cannot be read.
    NotWhole,
    Whole,
}

// What a program holds to be right. The rules are the library's, and no screen has one of its own.
interface ProgramRules {
    val limits: Limits

    // What is wrong with a name as it is typed, beside the name it had, which may be older than a rule.
    fun nameFault(typed: String, before: String?): NameFault?

    // Whether a movement loaded like this can be made lighter than nothing, by a band or a machine.
    fun takesAssistance(equipment: Equipment, isPair: Boolean): Boolean
}

// Where the program is kept.
interface ProgramStore : ProgramRules {
    // Ids for a routine and a movement still to be made, or none where the store cannot say.
    suspend fun newRoutineId(): String?

    suspend fun newMovementId(): String?

    suspend fun save(save: RoutineSave): Kept

    // Whether the routine is gone now. One that was gone already is.
    suspend fun delete(routine: String): Boolean
}

@Serializable
data class Routine(val id: String, val name: String, val lines: List<PlanLine>)

sealed interface LastTrained {
    // Until the whole log is here.
    data object NotKnown : LastTrained

    data object Never : LastTrained

    // By the days of the place where the phone is.
    data class DaysAgo(val days: Int) : LastTrained {
        companion object {
            // One that the phone's clock has yet to reach was today.
            fun between(startedAt: Instant, now: Instant, zone: ZoneId): DaysAgo {
                val day = startedAt.atZone(zone).toLocalDate()
                val today = now.atZone(zone).toLocalDate()

                return DaysAgo(ChronoUnit.DAYS.between(day, today).coerceAtLeast(0).toInt())
            }
        }
    }
}

// A workout of a routine that is over.
data class Training(val workout: String, val day: LocalDate, val countOfSets: Int, val countOfMovements: Int)

// The last set of a movement in the workouts that are over, and when that workout was.
data class LastSet(val loadKg: Double, val reps: Int, val trained: LastTrained.DaysAgo)

// A movement of a routine. Without sets its plan is open, and without a rest the app's own holds.
@Serializable
data class PlanLine(val movement: String, val sets: List<SetTarget> = emptyList(), val restSeconds: Int? = null)

// Without reps as many as one can, and without a load that of last time.
@Serializable
data class SetTarget(val reps: Int? = null, val loadKg: Double? = null)

// `isPair` says how many dumbbells it is lifted with, and nothing of any other equipment.
@Serializable
data class Movement(
    val id: String,
    val name: String,
    val equipment: Equipment,
    val isPair: Boolean = true,
    val formerNames: List<String> = emptyList(),
)

@Serializable
enum class Equipment { Barbell, Dumbbell, Bodyweight, Machine, Cable, Kettlebell, Other }

// A new movement has not been opened, and one that is changed was opened as it stood then.
@Serializable
data class MovementChange(val opened: Movement?, val movement: Movement)

// A routine beside what was opened in the editor, none where it is new, with the movements changed on the way. All of it is
// kept or nothing.
data class RoutineSave(
    val opened: Routine?,
    val id: String,
    val name: String,
    val lines: List<PlanLine>,
    val movements: List<MovementChange>,
)

data class Limits(
    val nameLength: Int,
    val movements: Int,
    val sets: Int,
    val reps: Int,
    val loadKg: Int,
    val loadDecimals: Int,
)

enum class NameFault { Missing, TooLong }

sealed interface Kept {
    data object Made : Kept

    data class Refused(val why: Refusal) : Kept

    data object NotWritten : Kept
}

// Why a routine is not kept as it is. The other reasons cannot be mended in the editor.
enum class Refusal { Name, NoMovement, TooManyMovements, Targets, LoadUnderZero, ChangedElsewhere, Gone, Other }
