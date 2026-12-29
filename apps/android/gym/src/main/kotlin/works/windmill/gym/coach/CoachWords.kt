package works.windmill.gym.coach

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.ZoneId
import works.windmill.gym.R
import works.windmill.gym.log.LogDates
import works.windmill.gym.log.spokenDay
import works.windmill.gym.routines.counted

private const val DOT = " · "

@Composable
internal fun Ability.words(): String = stringResource(
    when (this) {
        Ability.ListRoutines -> R.string.read_program
        Ability.ListMovements -> R.string.read_movement_list
        Ability.ListWorkouts -> R.string.read_recent_workouts
        Ability.ReadWorkout -> R.string.read_one_workout
        Ability.ReadWorkouts -> R.string.read_your_workouts
        Ability.LastTime -> R.string.read_last_time
        Ability.LastTimes -> R.string.read_last_times
        Ability.ReadRecords -> R.string.read_movement_history
        Ability.ListNotes -> R.string.read_notes
        Ability.ListWeighIns -> R.string.read_bodyweight
        Ability.MakeRoutine -> R.string.created_a_routine
        Ability.MakeMovement -> R.string.created_a_movement
        Ability.SaveNote -> R.string.saved_a_note
        Ability.EditNote -> R.string.edited_a_note
        Ability.DeleteNote -> R.string.deleted_a_note
        Ability.ProposeRoutineChange -> R.string.proposed_routine_change
        Ability.ProposeRoutineRemoval -> R.string.proposed_routine_removal
        Ability.ProposeWorkoutChange -> R.string.proposed_workout_change
    },
)

@Composable
internal fun ReadLine.words(): String = when (this) {
    is ReadLine.Workouts -> counted(R.plurals.read_workouts, count) + DOT + counted(R.plurals.count_of_weeks, weeks)
    ReadLine.MovementHistory -> stringResource(R.string.read_movement_history)
    ReadLine.Nothing -> stringResource(R.string.read_nothing)
}

// A step that opened workouts says how many.
@Composable
internal fun ReadStep.title(): String = when (detail) {
    is StepDetail.Workouts -> counted(R.plurals.read_workouts, detail.count)
    is StepDetail.Notes, is StepDetail.Routines, is StepDetail.OfMade, StepDetail.Nothing -> ability.words()
}

@Composable
internal fun StepDetail.words(dates: LogDates): String? = when (this) {
    is StepDetail.Workouts -> listOfNotNull(counted(R.plurals.count_of_weeks, weeks), began?.words(dates)).joinToString(DOT)
    is StepDetail.Notes -> counted(R.plurals.count_of_notes, count)
    is StepDetail.Routines -> names.joinToString(DOT).ifEmpty { null }
    is StepDetail.OfMade -> made.mapNotNull { it.name() }.joinToString(DOT).ifEmpty { null }
    StepDetail.Nothing -> null
}

private fun ClosedRange<Instant>.words(dates: LogDates): String {
    val zone = ZoneId.systemDefault()
    val first = dates.short(start.atZone(zone).toLocalDate())
    val last = dates.short(endInclusive.atZone(zone).toLocalDate())

    return if (first == last) first else "$first – $last"
}

@Composable
private fun Made.name(): String? = when (this) {
    is Made.OfRoutine -> routine.name
    is Made.OfMovement -> movement.name
    is Made.OfNote -> note.title
    is Made.OfProposal -> proposal.title()
    Made.GoneProposal -> null
}

// Push A · 5 changes. One from before anybody counted them has only its name.
@Composable
internal fun Proposal.title(): String {
    val about = when (target) {
        is ProposalTarget.OfRoutine -> target.name
        is ProposalTarget.OfWorkout -> stringResource(R.string.this_workout)
    }
    val asks = if (target.removes) stringResource(R.string.a_removal) else countOfChanges?.let { counted(R.plurals.count_of_changes, it) }

    return listOfNotNull(about, asks).joinToString(DOT)
}

private val ProposalTarget.removes: Boolean
    get() = when (this) {
        is ProposalTarget.OfRoutine -> isRemoval
        is ProposalTarget.OfWorkout -> false
    }

// One that waits says nothing.
@Composable
internal fun Proposal.outcome(): String? = when (standing) {
    ProposalStanding.Waiting -> null
    is ProposalStanding.Outdated -> stringResource(R.string.out_of_date)
    is ProposalStanding.Decided -> when (standing.verdict) {
        Verdict.Apply -> stringResource(if (target.removes) R.string.routine_removed else R.string.proposal_applied)
        Verdict.Dismiss -> stringResource(R.string.proposal_rejected)
    }
}

@Composable
internal fun ComesTo.words(): String? = when (this) {
    ComesTo.Answering -> stringResource(R.string.answering)
    ComesTo.Interrupted -> stringResource(R.string.interrupted)
    ComesTo.Stopped -> stringResource(R.string.stopped)
    ComesTo.Draft -> stringResource(R.string.draft)
    is ComesTo.OfProposal -> listOfNotNull(proposal.title(), proposal.outcome()).joinToString(DOT)
    is ComesTo.Routines -> counted(R.plurals.created_routines, count)
    ComesTo.Words -> null
}

// How an answer ended, where it did not end whole.
@Composable
internal fun Standing.ending(): String? = when (this) {
    is Standing.Working, Standing.WorkingElsewhere, Standing.Whole -> null
    Standing.CutShort -> stringResource(R.string.answer_cut_short)
    Standing.Declined -> stringResource(R.string.answer_declined)
    Standing.Failed -> stringResource(R.string.answer_failed)
    Standing.Stopped -> stringResource(R.string.answer_stopped)
    Standing.Interrupted -> stringResource(R.string.answer_interrupted)
}

@Composable
internal fun Instant.spokenDay(dates: LogDates, talks: Talks): String =
    dates.spokenDay(atZone(ZoneId.systemDefault()).toLocalDate(), talks.today)
