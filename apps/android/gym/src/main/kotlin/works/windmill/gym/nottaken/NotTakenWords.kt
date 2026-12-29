package works.windmill.gym.nottaken

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import works.windmill.design.theme.isTablet
import works.windmill.gym.R
import works.windmill.gym.log.LogDates
import works.windmill.gym.log.spokenDay
import works.windmill.gym.routines.counted

internal val NotTakenWorkout.shownName: String
    @Composable get() = name ?: stringResource(R.string.free_workout)

// Legs · Oct 22 · 4 sets, or 1 set from Legs · Oct 22 where the workout itself is there.
@Composable
internal fun NotTakenWorkout.title(dates: LogDates, today: LocalDate): String {
    val day = dates.spokenDay(startedAt.localDay, today)
    if (!isOnlySets) return "$shownName · $day · ${counted(R.plurals.count_of_sets, sets.size)}"

    return "${pluralStringResource(R.plurals.sets_from, sets.size, "${sets.size}", shownName)} · $day"
}

// What keeps it from the account, and the way out of that.
@Composable
internal fun NotTakenWorkout.reason(): String = why.words(sets.size)

@Composable
internal fun WhyNotTaken.words(countOfSets: Int): String = when (this) {
    WhyNotTaken.AccountWorkoutOpen -> stringResource(R.string.account_has_open_workout)
    WhyNotTaken.Overlap -> stringResource(R.string.overlaps_fix_times)
    is WhyNotTaken.Undated -> stringResource(R.string.times_do_not_line_up)
    is WhyNotTaken.TooManySets -> stringResource(R.string.over_most_sets)
    WhyNotTaken.MovementGone -> stringResource(R.string.movement_is_missing)
    WhyNotTaken.SetsMissed ->
        if (countOfSets == 1) stringResource(R.string.set_missed_workout) else counted(R.plurals.sets_missed_workout, countOfSets)
    WhyNotTaken.WorkoutDiscarded -> stringResource(R.string.workout_was_discarded)
    WhyNotTaken.ThereAlready -> stringResource(R.string.already_added_once)
    WhyNotTaken.Waits -> stringResource(R.string.not_on_log_yet)
    WhyNotTaken.LoadUnderZero -> stringResource(R.string.load_not_under_zero)
    WhyNotTaken.Other -> stringResource(R.string.refused_by_the_log)
}

@Composable
internal fun NotTakenWorkout.discardWords(): String =
    if (isOnlySets) counted(R.plurals.discard_sets, sets.size) else stringResource(R.string.discard_workout)

internal val copyIsGoneForGood: String
    @Composable get() = stringResource(if (isTablet) R.string.removes_copy_on_device else R.string.removes_copy_on_phone)

internal val Remedy.title: Int
    get() = when (this) {
        Remedy.KeepAsFinished -> R.string.keep_as_finished
        Remedy.Fix -> R.string.fix_workout
        Remedy.Retry -> R.string.retry
    }

internal val Instant.localTime: LocalDateTime get() = atZone(ZoneId.systemDefault()).toLocalDateTime()

internal val Instant.localDay: LocalDate get() = localTime.toLocalDate()

// The time alone, and with its day where that is another one than it is read beside.
internal fun LogDates.timeBeside(day: LocalDate, at: Instant): String =
    if (at.localDay == day) time(at) else "${short(at.localDay)} · ${time(at)}"
