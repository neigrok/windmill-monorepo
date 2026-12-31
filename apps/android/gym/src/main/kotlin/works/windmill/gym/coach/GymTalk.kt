package works.windmill.gym.coach

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import java.time.Instant
import works.windmill.coach.ReadStep
import works.windmill.coach.Worded
import works.windmill.design.words.Dates
import works.windmill.gym.R
import works.windmill.gym.coach.proposal.outcome
import works.windmill.gym.coach.proposal.title
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.counted

private const val DOT = " · "

// What Coach may read and do in the gym.
enum class Ability : Worded {
    ListRoutines,
    ListMovements,
    ListWorkouts,
    ReadWorkout,
    ReadWorkouts,
    LastTime,
    LastTimes,
    ReadRecords,
    ListNotes,
    ListWeighIns,
    MakeRoutine,
    MakeMovement,
    SaveNote,
    EditNote,
    DeleteNote,
    ProposeRoutineChange,
    ProposeRoutineRemoval,
    ProposeWorkoutChange,
    ShareWorkout,
    EndWorkoutLink;

    @Composable
    override fun words(): String = stringResource(
        when (this) {
            ListRoutines -> R.string.read_program
            ListMovements -> R.string.read_movement_list
            ListWorkouts -> R.string.read_recent_workouts
            ReadWorkout -> R.string.read_one_workout
            ReadWorkouts -> R.string.read_your_workouts
            LastTime -> R.string.read_last_time
            LastTimes -> R.string.read_last_times
            ReadRecords -> R.string.read_movement_history
            ListNotes -> R.string.read_notes
            ListWeighIns -> R.string.read_bodyweight
            MakeRoutine -> R.string.created_a_routine
            MakeMovement -> R.string.created_a_movement
            SaveNote -> R.string.saved_a_note
            EditNote -> R.string.edited_a_note
            DeleteNote -> R.string.deleted_a_note
            ProposeRoutineChange -> R.string.proposed_routine_change
            ProposeRoutineRemoval -> R.string.proposed_routine_removal
            ProposeWorkoutChange -> R.string.proposed_workout_change
            ShareWorkout -> R.string.shared_a_workout
            EndWorkoutLink -> R.string.ended_a_workout_link
        },
    )
}

// What an answer rests on, in one line.
sealed interface ReadLine : Worded {
    data class Workouts(val count: Int, val weeks: Int) : ReadLine

    data object MovementHistory : ReadLine

    // It made something and looked at nothing first.
    data object Nothing : ReadLine

    @Composable
    override fun words(): String = when (this) {
        is Workouts -> counted(R.plurals.read_workouts, count) + DOT + counted(R.plurals.count_of_weeks, weeks)
        MovementHistory -> stringResource(R.string.read_movement_history)
        Nothing -> stringResource(R.string.read_nothing)
    }
}

// Something Coach made that still stands, as it stands now.
sealed interface Made {
    data class OfRoutine(val routine: Routine) : Made

    data class OfMovement(val movement: Movement) : Made

    data class OfNote(val note: Note) : Made

    data class OfProposal(val proposal: Proposal) : Made

    data object GoneProposal : Made
}

data class GymStep(val ability: Ability, val detail: StepDetail) : ReadStep {
    // A step that opened workouts says how many.
    @Composable
    override fun title(): String = when (detail) {
        is StepDetail.Workouts -> counted(R.plurals.read_workouts, detail.count)
        is StepDetail.Notes, is StepDetail.Routines, is StepDetail.OfMade, StepDetail.Nothing -> ability.words()
    }

    @Composable
    override fun detail(dates: Dates): String? = detail.words(dates)
}

sealed interface StepDetail {
    // When the first and the last of them that are still there began, none where all are gone.
    data class Workouts(val count: Int, val weeks: Int, val began: ClosedRange<Instant>?) : StepDetail

    data class Notes(val count: Int) : StepDetail

    data class Routines(val names: List<String>) : StepDetail

    data class OfMade(val made: List<Made>) : StepDetail

    data object Nothing : StepDetail
}

@Composable
private fun StepDetail.words(dates: Dates): String? = when (this) {
    is StepDetail.Workouts -> listOfNotNull(counted(R.plurals.count_of_weeks, weeks), began?.words(dates)).joinToString(DOT)
    is StepDetail.Notes -> counted(R.plurals.count_of_notes, count)
    is StepDetail.Routines -> names.joinToString(DOT).ifEmpty { null }
    is StepDetail.OfMade -> made.mapNotNull { it.name() }.joinToString(DOT).ifEmpty { null }
    StepDetail.Nothing -> null
}

private fun ClosedRange<Instant>.words(dates: Dates): String {
    val first = dates.short(dates.day(start))
    val last = dates.short(dates.day(endInclusive))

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

// What a conversation about the gym came to.
sealed interface CameTo : Worded {
    data class OfProposal(val proposal: Proposal) : CameTo

    data class Routines(val count: Int) : CameTo

    @Composable
    override fun words(): String = when (this) {
        is OfProposal -> listOfNotNull(proposal.title(), proposal.outcome()).joinToString(DOT)
        is Routines -> counted(R.plurals.created_routines, count)
    }
}
