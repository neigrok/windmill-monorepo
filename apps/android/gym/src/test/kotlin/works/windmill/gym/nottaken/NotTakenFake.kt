package works.windmill.gym.nottaken

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import works.windmill.gym.log.LogEnd
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet

// Workouts that no account has taken, in memory, beside one that is in the log from noon to one. The library says what the
// account would refuse, and here it is only what a test needs.
class NotTakenFake(private val program: ProgramFake, waiting: List<NotTakenWorkout> = emptyList()) : NotTakenStore {
    val asked = mutableListOf<Pair<String, NotTakenAct>>()
    var end: LogEnd = LogEnd.Done

    // Holds the next answers back until a test lets them go.
    var gate = CompletableDeferred(Unit)

    var waiting by mutableStateOf(waiting)

    private val yesterday: LocalDate = LocalDate.of(2026, 10, 22)

    fun at(hour: Int, minute: Int): Instant = yesterday.atTime(hour, minute).atZone(ZoneId.systemDefault()).toInstant()

    fun notTaken(work: NotTakenWork) = NotTaken(waiting, ::trouble, work)

    override suspend fun perform(workout: String, act: NotTakenAct): LogEnd {
        asked += workout to act
        gate.await()
        if (end == LogEnd.Done) waiting = waiting.filter { it.id != workout }
        return end
    }

    fun legs(
        id: String,
        why: WhyNotTaken,
        remedy: Remedy?,
        movements: List<NotTakenMovement> = listOf(squats(12, 5), curls(12, 30)),
        finishedAt: Instant? = at(12, 45),
    ) = NotTakenWorkout(id, "Legs", "Legs", at(12, 0), finishedAt, isOnlySets = false, volumeKg = 1830.0, why, remedy, movements)

    fun setsOfLegs(id: String, why: WhyNotTaken, remedy: Remedy?, movements: List<NotTakenMovement> = listOf(curls(12, 30))) =
        legs(id, why, remedy, movements).copy(isOnlySets = true, volumeKg = 830.0)

    fun squats(hour: Int, minute: Int) = sets(program.squat, hour, minute, Lift(100.0, 5), Lift(105.0, 5))

    fun curls(hour: Int, minute: Int) = sets(program.curl, hour, minute, Lift(40.0, 10), Lift(45.0, 8))

    fun missing(hour: Int, minute: Int) = sets(program.curl.copy(id = "gone"), hour, minute, Lift(50.0, 10)).copy(movement = null)

    private fun sets(movement: Movement, hour: Int, minute: Int, vararg lifts: Lift) = NotTakenMovement(
        movement.id,
        movement,
        lifts.mapIndexed { at, lift -> NotTakenSet(LoggedSet("${movement.id} ${at + 1} at $hour", at + 1, lift), at(hour, minute).plusSeconds(240L * at)) },
    )

    private fun trouble(draft: WorkoutDraft): WhyNotTaken? {
        if (draft.sets.any { program.program.movement(it.movement) == null }) return WhyNotTaken.MovementGone
        if (draft.isOnlySets) return null

        val outside = draft.sets.filter { it.doneMs !in draft.startedMs..draft.finishedMs }.map { it.id }
        val crossesNoon = draft.startedMs < at(13, 0).toEpochMilli() && draft.finishedMs > at(12, 0).toEpochMilli()
        return when {
            outside.isNotEmpty() -> WhyNotTaken.Undated(outside.toSet())
            crossesNoon -> WhyNotTaken.Overlap
            else -> null
        }
    }
}
