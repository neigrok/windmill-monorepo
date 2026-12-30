package works.windmill.gym.log

import java.time.Instant
import java.time.LocalDate
import kotlinx.serialization.Serializable
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.WorkoutRefusal

// The log of one moment of the gym. A person who comes to it has it read, since that takes as long as the log is long.
interface Log {
    // None where it could not be read.
    suspend fun read(): History?
}

// What was trained and weighed, by the days of the place where the phone is. It never changes, so all that reads it shows
// one moment.
interface History {
    val today: LocalDate

    // Whether all that was ever logged is here. Until then nobody can say how much there is, or what was the best of it.
    val isWhole: Boolean

    // So many pages of it, from its newest workout on.
    fun page(count: Int): LogPage

    // None where it is no longer there.
    fun workout(id: String): FinishedWorkout?

    fun record(movement: String, window: ChartWindow): MovementRecord

    fun bodyweight(window: ChartWindow): Bodyweight

    // What a day's weigh-in says, if it has one.
    fun weighed(day: LocalDate): DayWeight? {
        val all = bodyweight(ChartWindow.All)
        return (listOfNotNull(all.latest) + all.earlier).find { it.day == day }
    }
}

// The days are the newest first, and so are the rows of each. The count of all workouts stands only at the end.
data class LogPage(val days: List<LogDay>, val hasOlder: Boolean, val countOfWorkouts: Int?)

data class LogDay(val day: LocalDate, val rows: List<LogRow>)

sealed interface LogRow {
    // `isBest` where it set a new best that no row of its own tells of.
    data class Trained(val workout: PastWorkout, val isBest: Boolean) : LogRow

    // An estimate that no workout before had reached.
    data class Best(val movement: Movement, val workout: String, val kg: Double) : LogRow

    // A month with a workout in every week of it.
    data class FullMonth(val firstDay: LocalDate) : LogRow

    data class Weighed(val weight: DayWeight) : LogRow
}

// A workout that is over. Without a name it followed no routine.
data class PastWorkout(
    val id: String,
    val name: String?,
    val day: LocalDate,
    val startedAt: Instant,
    val finishedAt: Instant,
    val minutes: Int,
    val countOfSets: Int,

    // Whether something keeps it, or a set of it, from its person's account.
    val isUnsent: Boolean = false,
)

// What a day's weigh-in says. It has no time where it was said on a later day.
data class DayWeight(val day: LocalDate, val kg: Double, val at: Instant?)

data class FinishedWorkout(
    val workout: PastWorkout,

    // None where one of its sets cannot be weighed.
    val volumeKg: Double?,

    // Whether it ended for nobody had touched it for hours.
    val closedItself: Boolean,
    val movements: List<FinishedMovement>,
)

data class FinishedMovement(val movement: Movement, val planned: Planned, val sets: List<FinishedSet>)

sealed interface Planned {
    // There was no plan, or none that says anything of this movement alone.
    data object Untold : Planned

    data object NotInPlan : Planned

    // Without sets the plan was open.
    data class Line(val sets: List<SetTarget>) : Planned
}

data class FinishedSet(val set: LoggedSet, val offPlan: OffPlan?)

sealed interface OffPlan {
    data class LoadOver(val kg: Double) : OffPlan

    data class LoadUnder(val kg: Double) : OffPlan

    data class RepsShort(val reps: Int) : OffPlan
}

// The last twelve weeks of a movement or ninety days of a bodyweight, or everything there is.
@Serializable
enum class ChartWindow { Recent, All }

// Numbers over time, the oldest first. A place is how far across the chart something stands, from 0 to 1.
data class Chart(
    val dots: List<ChartDot>,
    val months: List<ChartMonth>,
    val gaps: List<ChartGap>,
    val lowKg: Double,
    val middleKg: Double,
    val highKg: Double,
)

data class ChartDot(val day: LocalDate, val place: Float, val kg: Double)

data class ChartMonth(val firstDay: LocalDate, val place: Float)

// The days of two dots that lie far apart.
data class ChartGap(val after: LocalDate, val before: LocalDate)

// What a movement came to. Of one that nobody has lifted nothing is known.
data class MovementRecord(val headline: Headline?, val strength: Strength?, val rows: List<RecordRow>) {
    companion object {
        val Nothing = MovementRecord(headline = null, strength = null, rows = emptyList())
    }
}

// The best estimate, or the heaviest load of a movement that has none.
data class Headline(val isEstimated: Boolean, val kg: Double, val day: LocalDate)

data class RecordRow(val lift: Lift, val day: LocalDate, val isHeaviest: Boolean)

// How a movement's estimate went within a window. There is one estimate for each dot of the chart, which is missing while
// there is too little to draw.
data class Strength(
    val countOfWorkouts: Int,
    val estimates: List<EstimatedSet>,
    val chart: Chart?,

    // The best of the window where neither the chart nor the headline tells of it.
    val untoldBest: Estimate?,
)

data class Estimate(val day: LocalDate, val lift: Lift, val kg: Double)

// The best one of a workout. `isBest` where it is the best there ever was.
data class EstimatedSet(val workout: String, val estimate: Estimate, val isBest: Boolean)

// The latest weigh-in, those before it from the newest on, and a chart with one dot for each in the window, if there is any.
data class Bodyweight(val latest: DayWeight?, val earlier: List<DayWeight>, val chart: Chart?)

data class WeightLimits(val leastKg: Int, val mostKg: Int, val decimals: Int)

// Where the log is kept. By the time an act answers, what it made is in the newest moment.
interface LogStore {
    val weights: WeightLimits

    // In the place of what the day held before, if anything.
    suspend fun weigh(day: LocalDate, kg: Double): LogEnd

    suspend fun deleteWeighIn(day: LocalDate): LogEnd

    suspend fun discard(workout: String): LogEnd

    // `opened` is the set as the person saw it.
    suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String): LogEnd

    suspend fun deleteSet(workout: String, set: String): LogEnd

    // A movement's name and equipment, everywhere.
    suspend fun keepMovement(change: MovementChange): LogEnd

    // Reads once more what could not be read.
    suspend fun readAgain()
}

sealed interface LogEnd {
    data object Done : LogEnd

    data class Refused(val why: WorkoutRefusal) : LogEnd

    data object NotWritten : LogEnd
}
