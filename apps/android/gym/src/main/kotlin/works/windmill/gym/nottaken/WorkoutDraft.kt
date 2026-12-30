package works.windmill.gym.nottaken

import java.time.Duration
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import kotlinx.serialization.Serializable
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.SetDraft

// A workout that the account has not taken, as it is put right. A set that is left out is given up. Android keeps it for an
// app it has ended, by these names.
@Serializable
data class WorkoutDraft(
    val workout: String,
    val routine: String?,
    val isOnlySets: Boolean,
    val startedMs: Long,
    val finishedMs: Long,
    val sets: List<DraftSet>,
    val keepsRoutine: Boolean = true,
) {
    // Its movements in the order they were begun, each with its sets.
    val movements get() = sets.sortedBy(DraftSet::doneMs).groupBy(DraftSet::movement)

    fun find(set: String): DraftSet? = sets.find { it.id == set }

    // The whole workout moves along with its start, as an entry of a calendar does.
    fun startingAt(minute: LocalDateTime, zone: ZoneId): WorkoutDraft {
        val shift = shift(startedMs, minute, zone)

        return copy(
            startedMs = startedMs + shift,
            finishedMs = finishedMs + shift,
            sets = sets.map { it.copy(doneMs = it.doneMs + shift) },
        )
    }

    // Its end alone moves. One in the minute of the last set holds that.
    fun finishingAt(minute: LocalDateTime, zone: ZoneId): WorkoutDraft {
        val finished = finishedMs + shift(finishedMs, minute, zone)
        val last = sets.maxOfOrNull(DraftSet::doneMs) ?: finished

        return copy(finishedMs = if (isOneMinute(last, finished)) maxOf(last, finished) else finished)
    }

    // One in the minute that the workout begins or ends in is within it.
    fun doingAt(set: DraftSet, minute: LocalDateTime, zone: ZoneId): DraftSet {
        val done = set.doneMs + shift(set.doneMs, minute, zone)
        if (isOnlySets) return set.copy(doneMs = done)

        return when {
            isOneMinute(done, startedMs) && done < startedMs -> set.copy(doneMs = startedMs)
            isOneMinute(done, finishedMs) && done > finishedMs -> set.copy(doneMs = finishedMs)
            else -> set.copy(doneMs = done)
        }
    }

    fun with(set: DraftSet): WorkoutDraft = copy(sets = sets.map { if (it.id == set.id) set else it })

    fun without(set: String): WorkoutDraft = copy(sets = sets.filter { it.id != set })

    // Every set of one movement becomes one of another.
    fun swapping(movement: String, other: String): WorkoutDraft =
        copy(sets = sets.map { if (it.movement == movement) it.copy(movement = other) else it })

    // A form names no seconds, so those that an instant has stay with it.
    private fun shift(ms: Long, minute: LocalDateTime, zone: ZoneId): Long {
        val shown = Instant.ofEpochMilli(ms).truncatedTo(ChronoUnit.MINUTES)

        return Duration.between(shown, minute.truncatedTo(ChronoUnit.MINUTES).atZone(zone).toInstant()).toMillis()
    }

    private fun isOneMinute(left: Long, right: Long) =
        Instant.ofEpochMilli(left).truncatedTo(ChronoUnit.MINUTES) == Instant.ofEpochMilli(right).truncatedTo(ChronoUnit.MINUTES)
}

@Serializable
data class DraftSet(val id: String, val movement: String, val lift: Lift, val note: String, val doneMs: Long)

// One set as it is typed, by its number among those of its movement, beside how the workout has it.
@Serializable
data class OpenSet(
    val opened: DraftSet,
    val number: Int,
    val typed: SetDraft = SetDraft(opened.movement, LoggedSet(opened.id, number, opened.lift, opened.note)),
    val movement: String = opened.movement,
    val doneMs: Long = opened.doneMs,
) {
    // None while a number is missing.
    val left: DraftSet? get() = typed.lift?.let { DraftSet(opened.id, movement, it, typed.note, doneMs) }

    val isChanged get() = left != opened
}
