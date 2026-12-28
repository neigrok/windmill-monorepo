package works.windmill.app

import java.time.LocalDate
import works.windmill.gym.log.History
import works.windmill.gym.log.LogEnd
import works.windmill.gym.log.LogStore
import works.windmill.gym.log.WeightLimits
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.WorkoutRefusal

// The log over the newest moment of the gym. Each act says what stands once it is written, for where only that can tell.
class LogKeeper(private val newest: NewestGym, limits: () -> WeightLimits) : LogStore {
    override val weights by lazy(limits)

    override suspend fun weigh(day: LocalDate, kg: Double) = change({ it.log.weigh(day, kg) }) { it.kg(day) == kg }

    override suspend fun deleteWeighIn(day: LocalDate) = change({ it.log.deleteWeighIn(day) }) { it.kg(day) == null }

    override suspend fun discard(workout: String) = change({ it.workout.discard(workout) }) { it.workout(workout) == null }

    override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) =
        change({ it.workout.fix(workout, opened, lift, note) }) { now ->
            val stored = now.set(workout, opened.id)
            stored?.lift == lift && stored.note == note
        }

    override suspend fun deleteSet(workout: String, set: String) =
        change({ it.workout.delete(workout, set) }) { it.set(workout, set) == null }

    // It is written over the newest gym, so what the form was opened over has to stand there still.
    override suspend fun keepMovement(change: MovementChange): LogEnd {
        val end = newest.write(
            { now ->
                if (now.program.movement(change.movement.id) == change.opened) {
                    now.workout.keepMovement(change)
                } else {
                    GymEnd.Refused(WorkoutRefusal.PlanChanged)
                }
            },
        ) { _, now -> now.program.holds(change) }

        return outcome(end)
    }

    override suspend fun readAgain() {
        newest.read()
    }

    private suspend fun change(
        write: suspend (GymMoment) -> GymEnd<WorkoutRefusal>,
        stands: (now: History) -> Boolean,
    ): LogEnd = outcome(newest.write(write) { _, now -> now.log.read()?.let(stands) == true })

    private fun outcome(end: GymEnd.Known<WorkoutRefusal>): LogEnd = when (end) {
        GymEnd.Done -> LogEnd.Done
        is GymEnd.Refused -> LogEnd.Refused(end.why)
        GymEnd.NotWritten -> LogEnd.NotWritten
    }
}

private fun History.kg(day: LocalDate): Double? = weighed(day)?.kg

private fun History.set(workout: String, id: String): LoggedSet? =
    workout(workout)?.movements?.firstNotNullOfOrNull { movement -> movement.sets.find { it.set.id == id }?.set }
