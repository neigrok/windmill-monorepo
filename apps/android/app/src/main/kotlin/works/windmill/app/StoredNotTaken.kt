package works.windmill.app

import java.time.Instant
import works.windmill.core.FixedSet
import works.windmill.core.HeldGym
import works.windmill.core.NotTakenMovement as StoredMovement
import works.windmill.core.NotTakenWorkout as StoredWorkout
import works.windmill.core.Remedy as StoredRemedy
import works.windmill.core.SetValues
import works.windmill.core.WhyNotTaken as StoredWhy
import works.windmill.core.WorkoutFix
import works.windmill.gym.nottaken.NotTakenAct
import works.windmill.gym.nottaken.NotTakenMovement
import works.windmill.gym.nottaken.NotTakenSet
import works.windmill.gym.nottaken.NotTakenWorkout
import works.windmill.gym.nottaken.Remedy
import works.windmill.gym.nottaken.WhyNotTaken
import works.windmill.gym.nottaken.WorkoutDraft

// The workouts in the phone's store that the account has not taken, as one moment of the gym holds them.
class StoredNotTaken(private val held: HeldGym, private val writes: GymWrites) : NotTakenMoment {
    override val workouts = held.notTaken().map(::shownNotTaken)

    override fun trouble(draft: WorkoutDraft): WhyNotTaken? = held.trouble(draft.workout, storedFix(draft))?.let(::shownWhy)

    override suspend fun perform(workout: String, act: NotTakenAct) = writes.write(
        { device ->
            when (act) {
                NotTakenAct.Retry -> device.retryWorkout(held, workout)
                NotTakenAct.KeepAsFinished -> device.keepWorkoutAsFinished(held, workout)
                is NotTakenAct.Fix -> device.fixWorkout(held, workout, storedFix(act.draft))
                NotTakenAct.Discard -> device.discardNotTaken(held, workout)
            }
        },
        ::workoutRefusal,
    )
}

private fun storedFix(draft: WorkoutDraft) = WorkoutFix(
    draft.startedMs,
    draft.finishedMs,
    draft.keepsRoutine,
    draft.sets.map { FixedSet(it.id, it.movement, SetValues(it.lift.loadKg, it.lift.reps.toUInt(), it.note), it.doneMs) },
)

private fun shownNotTaken(held: StoredWorkout) = NotTakenWorkout(
    held.id,
    held.name,
    held.routineName,
    Instant.ofEpochMilli(held.startedAtMs),
    held.finishedAtMs?.let(Instant::ofEpochMilli),
    held.isOnlySets,
    held.volumeKg,
    shownWhy(held.why),
    held.remedy?.let(::shownRemedy),
    held.movements.map(::shownNotTakenMovement),
)

private fun shownNotTakenMovement(held: StoredMovement) = NotTakenMovement(
    held.id,
    held.movement?.let(::shownMovement),
    held.sets.mapIndexed { at, set -> NotTakenSet(shownSet(at + 1, set.set), Instant.ofEpochMilli(set.doneAtMs)) },
)

internal fun shownRemedy(remedy: StoredRemedy): Remedy = when (remedy) {
    StoredRemedy.KEEP_AS_FINISHED -> Remedy.KeepAsFinished
    StoredRemedy.FIX -> Remedy.Fix
    StoredRemedy.RETRY -> Remedy.Retry
}

internal fun shownWhy(why: StoredWhy): WhyNotTaken = when (why) {
    StoredWhy.AccountWorkoutOpen -> WhyNotTaken.AccountWorkoutOpen
    StoredWhy.Overlap -> WhyNotTaken.Overlap
    is StoredWhy.Undated -> WhyNotTaken.Undated(why.outside.toSet())
    is StoredWhy.TooManySets -> WhyNotTaken.TooManySets(why.excess.toInt())
    StoredWhy.MovementGone -> WhyNotTaken.MovementGone
    StoredWhy.SetsMissed -> WhyNotTaken.SetsMissed
    StoredWhy.WorkoutDiscarded -> WhyNotTaken.WorkoutDiscarded
    StoredWhy.ThereAlready -> WhyNotTaken.ThereAlready
    StoredWhy.Waits -> WhyNotTaken.Waits
    StoredWhy.LoadUnderZero -> WhyNotTaken.LoadUnderZero
    is StoredWhy.Other -> WhyNotTaken.Other(why.code)
}
