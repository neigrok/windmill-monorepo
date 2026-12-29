package works.windmill.app

import java.time.Duration
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Receipt
import works.windmill.gym.workout.Saving
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutMovement
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.WorkoutStore

// How a tap outside the app ended.
enum class LoggedOutside { Logged, Over, Changed, NotWritten }

// The workout over the newest moment of the gym. Each act says what stands once it is written, for where only that can tell.
class WorkoutKeeper(private val newest: NewestGym, rules: WorkoutRules) : WorkoutStore, WorkoutRules by rules {
    override suspend fun start(routine: String?): Outcome {
        val end = newest.write({ it.workout.start(routine) }) { before, now ->
            val open = now.workout.open
            open != null && open.id != before.workout.open?.id
        }

        // What could not be read has no name to answer with. A second try is told that it is open.
        return outcome(end, newest.workout?.id)
    }

    override suspend fun log(workout: String, set: NewSet, movesOn: Boolean) = change(workout, { it.log(workout, set, movesOn) }) { now ->
        now.movement(set.movement)?.logged?.find { it.number == set.number }?.lift == set.lift
    }

    // The numbers that a card or a tile showed, tapped where nobody sees the rack.
    suspend fun logOutside(workout: String, set: NewSet): LoggedOutside {
        val open = newest.workout
        if (!newest.isWorkoutRead) return LoggedOutside.NotWritten
        if (open?.id != workout) return LoggedOutside.Over

        // The same card tapped twice, or a second tap that lands on the next set's card as it takes the place of the first.
        val stored = open.movement(set.movement)?.logged?.find { it.number == set.number }
        val sinceLast = open.lastSetAt?.let { Duration.between(it, now()).toMillis() }
        if (stored?.lift == set.lift || sinceLast in ONE_TAP_MS) return LoggedOutside.Logged

        return when (val outcome = log(workout, set, movesOn = true)) {
            is Outcome.Made -> LoggedOutside.Logged
            is Outcome.Refused -> if (outcome.why == WorkoutRefusal.NoLongerOpen) LoggedOutside.Over else LoggedOutside.Changed
            Outcome.NotWritten -> LoggedOutside.NotWritten
        }
    }

    override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) =
        change(workout, { it.fix(workout, opened, lift, note) }) { now ->
            val stored = now.set(opened.id)
            stored?.lift == lift && stored.note == note
        }

    override suspend fun delete(workout: String, set: String) =
        change(workout, { it.delete(workout, set) }) { it.set(set) == null }

    override suspend fun change(workout: String, opened: PlanLine, plan: PlanLine) =
        change(workout, { it.change(workout, opened, plan) }) { it.movement(plan.movement)?.plan == plan }

    override suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean) =
        change(workout, { it.swap(workout, opened, plan, to, isNew) }) { now ->
            now.movement(to.id) != null && now.movement(opened.movement) == null
        }

    override suspend fun add(workout: String, movement: Movement, isNew: Boolean) =
        change(workout, { it.add(workout, movement, isNew) }) { it.movement(movement.id) != null }

    override suspend fun remove(workout: String, movement: String) =
        change(workout, { it.remove(workout, movement) }) { it.movement(movement) == null }

    override suspend fun move(workout: String, movement: String, to: Int) =
        change(workout, { it.move(workout, movement, to) }) { now ->
            now.movements.map(WorkoutMovement::id).indexOf(movement) == to.coerceIn(now.movements.indices)
        }

    // It is written over the newest gym, so what the form was opened over has to stand there still.
    override suspend fun keepMovement(workout: String, change: MovementChange): Outcome {
        val end = newest.write(
            { now ->
                when {
                    now.workout.open?.id != workout -> GymEnd.Refused(WorkoutRefusal.NoLongerOpen)
                    now.program.movement(change.movement.id) != change.opened -> GymEnd.Refused(WorkoutRefusal.PlanChanged)
                    else -> now.workout.keepMovement(change)
                }
            },
        ) { _, now -> now.program.holds(change) }

        return outcome(end, workout)
    }

    override suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?) {
        newest.write({ it.workout.keepPlace(workout, place, dialled) }) { _, now -> now.workout.open?.place == place }
    }

    override suspend fun finish(workout: String): Outcome {
        val end = newest.write({ it.workout.finish(workout) }) { _, now -> now.workout.isRead && now.workout.open?.id != workout }

        return outcome(end, workout)
    }

    override suspend fun discard(workout: String): Outcome {
        val end = newest.write({ it.workout.discard(workout) }) { _, now ->
            now.workout.isRead && now.workout.open?.id != workout && newest.receipt(workout) == AskedReceipt.NoneEnded
        }

        return outcome(end, workout)
    }

    override suspend fun receipt(workout: String): Receipt? = when (val asked = newest.receipt(workout)) {
        is AskedReceipt.Told -> asked.receipt
        AskedReceipt.NoneEnded, AskedReceipt.Unread -> null
    }

    override suspend fun saveToRoutine(workout: String): Outcome {
        val end = newest.write({ it.workout.saveToRoutine(workout) }) { _, _ -> receipt(workout)?.saving == Saving.None }

        return outcome(end, workout)
    }

    override suspend fun readAgain() {
        newest.read()
    }

    // In the workout while it is open: the sets of one that is over are the log's, and its keeper's.
    private suspend fun change(
        workout: String,
        write: suspend (WorkoutMoment) -> GymEnd<WorkoutRefusal>,
        stands: (now: Workout) -> Boolean,
    ): Outcome {
        val refused = GymEnd.Refused(WorkoutRefusal.NoLongerOpen)
        val end = newest.write({ if (it.workout.open?.id == workout) write(it.workout) else refused }) { _, now ->
            now.workout.open?.takeIf { it.id == workout }?.let(stands) == true
        }

        return outcome(end, workout)
    }

    private fun outcome(end: GymEnd.Known<WorkoutRefusal>, workout: String?): Outcome = when (end) {
        GymEnd.Done -> if (workout == null) Outcome.NotWritten else Outcome.Made(workout)
        is GymEnd.Refused -> Outcome.Refused(end.why)
        GymEnd.NotWritten -> Outcome.NotWritten
    }
}

// Nobody lifts a set so soon after another.
private val ONE_TAP_MS = 0L..999L

private fun Workout.set(id: String) = movements.firstNotNullOfOrNull { movement -> movement.logged.find { it.id == id } }
