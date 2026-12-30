package works.windmill.gym.nottaken

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import java.time.ZoneId
import works.windmill.design.R as Design
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.log.LogEnd
import works.windmill.gym.log.logDates
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementPicker
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.numbers
import works.windmill.gym.workout.ClosedPage
import works.windmill.gym.workout.FixSet
import works.windmill.gym.workout.RackRules
import works.windmill.gym.workout.SetActs
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutRules

// Everything that these pages share, from the room's side.
internal class NotTakenPlace(
    val notTaken: NotTaken,
    val pages: NotTakenPages,
    val program: Program,
    val rules: ProgramRules,
    val workoutRules: WorkoutRules,
    val snackbar: @Composable () -> Unit,
) {
    val open = pages.open
    val work = notTaken.work
    val today: LocalDate = program.today

    fun act(remedy: Remedy, workout: NotTakenWorkout) = when (remedy) {
        Remedy.KeepAsFinished -> work.perform(workout.id, NotTakenAct.KeepAsFinished)
        Remedy.Retry -> work.perform(workout.id, NotTakenAct.Retry)
        Remedy.Fix -> pages.fix(workout)
    }
}

private val NotTakenPlace.numbers: Numbers
    @Composable get() = numbers(rules.limits)

@Composable
internal fun NotTakenList(place: NotTakenPlace) {
    val last = whileOpen(place.notTaken.workouts.ifEmpty { null }).orEmpty()

    // With the last of them its page has nothing to show.
    LaunchedEffect(place.notTaken.workouts.isEmpty()) { if (place.notTaken.workouts.isEmpty()) place.pages.closeList() }

    NotTakenListPage(last, place.today, onOpen = { place.pages.openWorkout(it.id) }, place.pages::goBack, place.snackbar)
}

@Composable
internal fun NotTakenWorkoutPage(place: NotTakenPlace) {
    val id = whileOpen(place.open.workout) ?: return
    val pages = place.pages
    val stored = place.notTaken.find(id)

    // One that is being sent or given up here stays in sight until its page has closed.
    val last = whileOpen(stored)
    val isLeaving = place.open.workout == null || place.work.underWay?.workout == id || place.work.answer?.asked?.workout == id
    val shown = stored ?: last.takeIf { isLeaving }

    if (shown == null) {
        ClosedPage(pages::goBack) { StatePage(StateSymbol.Gone, stringResource(R.string.workout_no_longer_here)) }
        return
    }

    NotTakenPage(
        shown,
        place.today,
        place.numbers,
        isWorking = place.work.underWay?.workout == id,
        NotTakenPageActs(onRemedy = { place.act(it, shown) }, onDiscard = { pages.askToDiscard(true) }, onBack = pages::goBack),
        place.snackbar,
    )

    if (place.open.isDiscardAsked) {
        DiscardNotTaken(shown, onNo = { pages.askToDiscard(false) }) {
            pages.askToDiscard(false)
            place.work.perform(id, NotTakenAct.Discard)
        }
    }
}

@Composable
internal fun FixWorkoutPage(place: NotTakenPlace) {
    val fix = whileOpen(place.open.fix) ?: return
    val pages = place.pages
    val trouble = remember(place.notTaken, fix.draft) { place.notTaken.trouble(fix.draft) }

    FixWorkout(
        fix,
        trouble,
        place.program,
        place.today,
        place.numbers,
        isSaving = place.work.underWay?.workout == fix.draft.workout,
        FixActs(
            onChange = pages::change,
            onSet = pages::openSet,
            onSwap = { pages.pick(PickFor.Movement(it)) },
            onSave = { place.work.perform(fix.draft.workout, NotTakenAct.Fix(fix.draft)) },
            onClose = pages::goBack,
        ),
        place.snackbar,
    )

    FixSetOver(place)
}

@Composable
private fun FixSetOver(place: NotTakenPlace) {
    val set = whileOpen(place.open.fix?.set) ?: return
    val draft = whileOpen(place.open.fix?.draft) ?: return
    val pages = place.pages
    val movement = place.program.movement(set.movement) ?: Movement(set.movement, stringResource(R.string.missing_movement), Equipment.Other)

    key(set.opened.id) {
        FixSet(
            isOpen = place.open.fix?.set != null && place.open.fix.picking == null,
            set.typed,
            movement,
            RackRules(place.rules, place.workoutRules),
            isSaving = false,
            SetActs(onChange = { pages.change(set.copy(typed = it)) }, onSave = pages::keepSet, onDelete = pages::deleteSet, onClose = pages::closeSet),
            snackbar = {},
            isChanged = set.isChanged,
        ) {
            Column(Modifier.padding(horizontal = Space.side)) {
                ListRow(
                    RowWords(stringResource(R.string.movement_in_form), movement.name),
                    voice = RowVoice.Body,
                    place = RowPlace.Bare,
                    acts = RowActs(onTap = { pages.pick(PickFor.Set) }),
                    trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null) },
                )
                Moment(R.string.set_time, set.doneMs, place.today, logDates(place.today), RowPlace.Bare) {
                    val moved = draft.doingAt(set.opened.copy(doneMs = set.doneMs), it, ZoneId.systemDefault())
                    pages.change(set.copy(doneMs = moved.doneMs))
                }
            }
        }
    }
}

@Composable
internal fun NotTakenPickerPage(place: NotTakenPlace) {
    val picking = whileOpen(place.open.fix?.picking) ?: return
    val now = when (picking) {
        PickFor.Set -> place.open.fix?.set?.movement
        is PickFor.Movement -> picking.id
    }

    MovementPicker(
        place.program,
        place.numbers,
        isInRoutine = { it.id == now },
        onPick = { place.pages.choose(it.id) },
        onNew = null,
        onBack = place.pages::goBack,
        place.snackbar,
        title = stringResource(R.string.swap_movement),
    )
}

// Closes what is done, and says what is not over the foot of the page that asked.
@Composable
internal fun NotTakenAnswers(place: NotTakenPlace, snacks: SnackbarHostState) {
    val answer = place.work.answer
    val refusal = when (val end = answer?.end) {
        is LogEnd.Refused -> refusalWords(end.why)
        LogEnd.NotWritten -> R.string.gym_not_saved
        LogEnd.Done, null -> null
    }?.let { stringResource(it) }

    LaunchedEffect(answer) {
        if (answer == null) return@LaunchedEffect

        val isGone = answer.end == LogEnd.Done || answer.end == LogEnd.Refused(WorkoutRefusal.NoLongerOpen)
        if (isGone) place.pages.closeWorkout(answer.asked.workout)
        refusal?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) }
        place.work.take(answer)
    }
}

@StringRes
private fun refusalWords(why: WorkoutRefusal): Int = when (why) {
    WorkoutRefusal.NoLongerOpen -> R.string.workout_no_longer_here
    WorkoutRefusal.AlreadyOpen -> R.string.finish_open_workout_first
    WorkoutRefusal.LoadUnderZero -> R.string.load_not_under_zero
    WorkoutRefusal.Note -> R.string.note_too_long
    WorkoutRefusal.Lift -> R.string.check_load_and_reps
    WorkoutRefusal.SetChanged,
    WorkoutRefusal.SetGone,
    WorkoutRefusal.PlanChanged,
    WorkoutRefusal.MovementLogged,
    WorkoutRefusal.Targets,
    WorkoutRefusal.TooManyMovements,
    WorkoutRefusal.MovementName,
    WorkoutRefusal.RoutineGone,
    WorkoutRefusal.RoutineChanged,
    WorkoutRefusal.Other,
    -> R.string.gym_not_saved
}
