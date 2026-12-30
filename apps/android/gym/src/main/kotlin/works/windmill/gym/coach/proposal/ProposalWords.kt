package works.windmill.gym.coach.proposal

import android.icu.text.MessageFormat
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.gym.R
import works.windmill.gym.coach.Author
import works.windmill.gym.coach.ChangeKind
import works.windmill.gym.coach.ChangedValue
import works.windmill.gym.coach.DecisionRefusal
import works.windmill.gym.coach.NotApplied
import works.windmill.gym.coach.OutdatedBy
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.Sides
import works.windmill.gym.coach.Verdict
import works.windmill.gym.log.LogDates
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.counted

private const val DOT = " · "
private const val TIMES = " × "

// So many seconds of rest are said in minutes, where they are whole ones.
private const val LONG_REST = 120

// What the words of a proposal are read from beside it.
internal class ProposalReader(val program: Program, val numbers: Numbers, val dates: LogDates)

// One line of a change: what it is about, and the words on its two sides.
internal class ValueWords(val label: String, val sides: Sides<String>)

internal val Proposal.isRemoval: Boolean
    get() = when (target) {
        is ProposalTarget.OfRoutine -> target.isRemoval
        is ProposalTarget.OfWorkout -> false
    }

@Composable
internal fun ProposalTarget.name(): String = when (this) {
    is ProposalTarget.OfRoutine -> name ?: stringResource(R.string.routine)
    is ProposalTarget.OfWorkout -> stringResource(R.string.this_workout)
}

// The name a connected tool gave is somebody else's text: one line, and none where nothing can be read in it.
private val Author.Agent.oneLine: String?
    get() = name?.replace(Regex("\\s+"), " ")?.trim()?.ifEmpty { null }

@Composable
internal fun Author.words(): String = when (this) {
    Author.Coach -> stringResource(OfCoach.string.coach)
    is Author.Agent -> oneLine ?: stringResource(R.string.a_connected_tool)
}

@Composable
private fun Author.from(): String = when (this) {
    Author.Coach -> stringResource(R.string.from_whom, words())
    is Author.Agent -> oneLine?.let { stringResource(R.string.from_whom, it) } ?: stringResource(R.string.from_a_connected_tool)
}

// Whose word it is, and since when, as far as the account has said it.
@Composable
internal fun Proposal.origin(dates: LogDates): String =
    if (madeAt == null) author.from() else author.from() + DOT + dates.moment(madeAt)

// Push A · 5 changes. One from before anybody counted them has only its name.
@Composable
internal fun Proposal.title(): String {
    val about = when (target) {
        is ProposalTarget.OfRoutine -> target.name
        is ProposalTarget.OfWorkout -> stringResource(R.string.this_workout)
    }
    val asks = if (isRemoval) stringResource(R.string.a_removal) else countOfChanges?.let { counted(OfCoach.plurals.count_of_changes, it) }

    return listOfNotNull(about, asks).joinToString(DOT)
}

// One that waits says nothing.
@Composable
internal fun Proposal.outcome(): String? = when (standing) {
    ProposalStanding.Waiting -> null
    is ProposalStanding.Outdated -> stringResource(OfCoach.string.out_of_date)
    is ProposalStanding.Decided -> when (standing.verdict) {
        Verdict.Apply -> stringResource(if (isRemoval) R.string.routine_removed else OfCoach.string.proposal_applied)
        Verdict.Dismiss -> stringResource(OfCoach.string.proposal_rejected)
    }
}

@StringRes
internal fun ChangeKind.words(): Int = when (this) {
    ChangeKind.Renamed -> R.string.renamed_in_proposal
    ChangeKind.Moved -> R.string.moved_in_plan
    ChangeKind.Retargeted -> R.string.changed_in_proposal
    ChangeKind.Removed -> R.string.removed_from_plan
    ChangeKind.Added -> R.string.added_to_plan
}

@DrawableRes
internal fun ChangeKind.symbol(): Int = when (this) {
    ChangeKind.Renamed, ChangeKind.Retargeted -> Design.drawable.edit
    ChangeKind.Moved -> Design.drawable.swap_vert
    ChangeKind.Removed -> Design.drawable.remove
    ChangeKind.Added -> Design.drawable.add
}

@Composable
internal fun ChangeKind.ink(): Color = when (this) {
    ChangeKind.Renamed, ChangeKind.Retargeted, ChangeKind.Added -> MaterialTheme.colorScheme.primary
    ChangeKind.Moved -> MaterialTheme.colorScheme.onSurfaceVariant
    ChangeKind.Removed -> MaterialTheme.colorScheme.error
}

@Composable
internal fun ChangedValue.words(movement: Movement?, numbers: Numbers): ValueWords = when (this) {
    is ChangedValue.Name -> ValueWords(stringResource(R.string.movement_name), sides)
    is ChangedValue.Place -> ValueWords(stringResource(R.string.place_in_order), sides.each { place(it) })
    is ChangedValue.CountOfSets -> ValueWords(stringResource(R.string.sets), sides.each { it.toString() })
    is ChangedValue.Reps -> ValueWords(stringResource(R.string.reps), sides.each { reps(it) })
    is ChangedValue.Load -> ValueWords(
        stringResource(R.string.load),
        sides.each { if (it == null) stringResource(R.string.last_time) else load(it, movement, numbers) },
    )
    is ChangedValue.Target -> ValueWords(stringResource(R.string.target), sides.each { target(it, movement, numbers) })
    is ChangedValue.OfSet -> ValueWords(
        stringResource(R.string.set_number, number.toString()),
        sides.each { set(it, movement, numbers) },
    )
    is ChangedValue.Rest -> ValueWords(stringResource(R.string.rest), sides.each { rest(it) })
}

@Composable
private fun <T> Sides<T>.each(words: @Composable (T) -> String): Sides<String> = when (this) {
    is Sides.Changed -> Sides.Changed(words(from), words(to))
    is Sides.Same -> Sides.Same(words(value))
    is Sides.New -> Sides.New(words(value))
    is Sides.Gone -> Sides.Gone(words(value))
}

// 3rd in English, and the number alone where a language has no such short word.
@Composable
private fun place(at: Int): String {
    val language = LocalConfiguration.current.locales[0]

    return if (language.language == "en") MessageFormat("{0,ordinal}", language).format(arrayOf(at + 1)) else "${at + 1}"
}

@Composable
private fun reps(count: Int?): String = count?.toString() ?: stringResource(R.string.max)

@Composable
private fun load(kg: Double, movement: Movement?, numbers: Numbers): String {
    val isPair = movement?.equipment == Equipment.Dumbbell && movement.isPair

    return numbers.load(kg, stringResource(if (isPair) R.string.kg_each else R.string.kg))
}

@Composable
private fun set(set: SetTarget, movement: Movement?, numbers: Numbers): String = when {
    set.loadKg != null -> "${reps(set.reps)}$TIMES${load(set.loadKg, movement, numbers)}"
    set.reps != null -> counted(R.plurals.count_of_reps, set.reps)
    else -> stringResource(R.string.max_reps)
}

@Composable
private fun target(sets: List<SetTarget>, movement: Movement?, numbers: Numbers): String {
    val first = sets.firstOrNull() ?: return stringResource(R.string.no_target)
    if (sets.any { it != first }) return sets.map { set(it, movement, numbers) }.joinToString(", ")
    if (first.loadKg == null) return "${sets.size}$TIMES${reps(first.reps)}"

    return stringResource(R.string.target_at_load, sets.size.toString(), reps(first.reps), load(first.loadKg, movement, numbers))
}

@Composable
private fun rest(seconds: Int?): String = when {
    seconds == null -> stringResource(R.string.default_rest)
    seconds >= LONG_REST && seconds % 60 == 0 -> stringResource(R.string.rest_in_minutes, (seconds / 60).toString())
    else -> stringResource(R.string.rest_in_seconds, seconds.toString())
}

// Why it can no longer be applied.
@Composable
internal fun Proposal.reason(by: OutdatedBy, program: Program): String = when (by) {
    OutdatedBy.Replaced, OutdatedBy.Superseded -> stringResource(R.string.proposal_was_replaced)
    OutdatedBy.RoutineChanged -> stringResource(R.string.routine_changed_after, target.name())
    OutdatedBy.WorkoutChanged -> stringResource(R.string.workout_changed_since)
    OutdatedBy.WorkoutFinished -> stringResource(R.string.workout_has_finished)
    OutdatedBy.WorkoutMoved -> {
        val logged = loggedSince?.let(program::movement)
        if (logged == null) stringResource(R.string.movement_logged_since) else stringResource(R.string.logged_since, logged.name)
    }
}

@Composable
private fun Proposal.notAppliedFor(by: OutdatedBy): String = when (by) {
    OutdatedBy.Replaced, OutdatedBy.Superseded -> stringResource(R.string.replaced_not_applied)
    OutdatedBy.RoutineChanged -> stringResource(R.string.changed_since_not_applied, target.name())
    OutdatedBy.WorkoutChanged, OutdatedBy.WorkoutFinished, OutdatedBy.WorkoutMoved ->
        stringResource(R.string.out_of_date_not_applied)
}

// Why the account did not follow what was applied here.
@Composable
internal fun Proposal.words(why: NotApplied): String = when (why) {
    is NotApplied.Outdated -> notAppliedFor(why.by)
    NotApplied.Settled -> stringResource(R.string.already_answered_not_applied)
    NotApplied.RoutineGone -> stringResource(R.string.routine_gone_not_applied, target.name())
    NotApplied.Other -> stringResource(R.string.not_applied)
}

// Why a decision was not done.
@Composable
internal fun Proposal.words(refusal: DecisionRefusal): String = when (refusal) {
    is DecisionRefusal.Settled -> stringResource(R.string.already_answered_not_applied)
    is DecisionRefusal.Outdated -> notAppliedFor(refusal.by)
    DecisionRefusal.Gone -> stringResource(R.string.proposal_is_gone)
    DecisionRefusal.Targets, DecisionRefusal.Other -> stringResource(R.string.not_applied)
}
