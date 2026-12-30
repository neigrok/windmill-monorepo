package works.windmill.gym

import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import works.windmill.gym.routines.Numbers
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.words

// A change to the gym that the person's account did not take.
data class RefusedChange(val id: String, val why: WhyRefused, val set: RefusedSet? = null)

// A set that no workout has, as it was lifted. Its movement may be known no longer.
data class RefusedSet(val movement: String?, val lift: Lift)

sealed interface WhyRefused {
    data object ChangedElsewhere : WhyRefused

    data object Gone : WhyRefused

    data object ThereAlready : WhyRefused

    data class Full(val cap: Int) : WhyRefused

    data object WeighInAhead : WhyRefused

    data object WorkoutFinished : WhyRefused

    data object WorkoutOpen : WhyRefused

    data object WorkoutOverlap : WhyRefused

    data object WorkoutChanged : WhyRefused

    data object WorkoutUndated : WhyRefused

    data object MovementGone : WhyRefused

    data object MovementLogged : WhyRefused

    data object ProposalSettled : WhyRefused

    data object ProposalOutdated : WhyRefused

    data object Other : WhyRefused
}

// Says it over the foot of every page until the person closes it, and then the one before it. A set is named on every
// page: by the time the account answers, its workout is seldom open here any more.
@Composable
internal fun RefusedLine(
    refused: RefusedChange?,
    numbers: Numbers,
    line: SnackbarHostState,
    snacks: SnackbarHostState,
    onClose: suspend () -> Boolean,
) {
    val words = refused?.words(numbers)
    val notClosed = stringResource(R.string.line_not_closed)

    LaunchedEffect(refused, words) {
        if (words == null) return@LaunchedEffect

        do {
            line.showSnackbar(words, withDismissAction = true, duration = SnackbarDuration.Indefinite)
            val isClosed = onClose()
            if (!isClosed) snacks.showSnackbar(notClosed, duration = SnackbarDuration.Long)
        } while (!isClosed)
    }
}

@Composable
private fun RefusedChange.words(numbers: Numbers): String {
    val reason = why.words()
    if (set == null) return reason

    val lifted = "${set.movement ?: stringResource(R.string.unknown_movement)} ${set.lift.words(numbers)}"
    if (why is WhyRefused.Full) return pluralStringResource(R.plurals.set_not_sent_no_room, why.cap, lifted, "${why.cap}")

    return stringResource(R.string.set_not_sent, lifted, reason)
}

@Composable
private fun WhyRefused.words(): String = when (this) {
    WhyRefused.ChangedElsewhere -> stringResource(R.string.changed_elsewhere)
    WhyRefused.Gone -> stringResource(R.string.no_longer_available)
    WhyRefused.ThereAlready -> stringResource(R.string.change_already_exists)
    is WhyRefused.Full -> stringResource(R.string.room_for, "$cap")
    WhyRefused.WeighInAhead -> stringResource(R.string.choose_today_or_earlier)
    WhyRefused.WorkoutFinished -> stringResource(R.string.workout_already_finished)
    WhyRefused.WorkoutOpen -> stringResource(R.string.finish_open_workout_first)
    WhyRefused.WorkoutOverlap -> stringResource(R.string.workout_overlaps)
    WhyRefused.WorkoutChanged -> stringResource(R.string.workout_changed_elsewhere)
    WhyRefused.WorkoutUndated -> stringResource(R.string.check_start_and_finish)
    WhyRefused.MovementGone -> stringResource(R.string.movement_no_longer_available)
    WhyRefused.MovementLogged -> stringResource(R.string.movement_already_logged)
    WhyRefused.ProposalSettled -> stringResource(R.string.proposal_already_answered)
    WhyRefused.ProposalOutdated -> stringResource(R.string.proposal_out_of_date)
    WhyRefused.Other -> stringResource(R.string.change_not_accepted)
}
