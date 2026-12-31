package works.windmill.gym.log

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.FloatingButton
import works.windmill.design.acts.rememberTouch
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.gym.R
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementForm
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.numbers
import works.windmill.gym.sharing.WorkoutLinkSheet
import works.windmill.gym.sharing.WorkoutSharing
import works.windmill.gym.workout.ClosedPage
import works.windmill.gym.workout.DiscardQuestion
import works.windmill.gym.workout.FixSet
import works.windmill.gym.workout.NotRead
import works.windmill.gym.workout.RackRules
import works.windmill.gym.workout.SetActs
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.words

// The log as it stands, the work on it, which outlives the screen, and the links of its workouts.
class Logs(val log: Log, val work: LogWork, val sharing: WorkoutSharing)

internal sealed interface LogRead {
    data object Waiting : LogRead

    data object Unread : LogRead

    // `isNewest` is false while a newer moment is being read.
    data class Told(val history: History, val isNewest: Boolean = true) : LogRead
}

// What was read last, and the log that it was read from.
private class LastRead(val log: Log?, val read: LogRead)

// Has the log of the newest moment read while somebody looks at it. Until that has come the one before it stays in sight.
@Composable
internal fun readLog(log: Log, isInSight: Boolean): LogRead {
    var last by retain { mutableStateOf(LastRead(log = null, LogRead.Waiting)) }

    LaunchedEffect(log, isInSight) {
        if (isInSight) last = LastRead(log, log.read()?.let { LogRead.Told(it) } ?: LogRead.Unread)
    }

    return when (val read = last.read) {
        is LogRead.Told -> read.copy(isNewest = last.log === log)
        LogRead.Waiting, LogRead.Unread -> read
    }
}

// Everything that the pages of the log share, from the room's side.
internal class LogPlace(
    val read: LogRead,
    val work: LogWork,
    val pages: LogPages,
    val program: Program,
    val programWork: ProgramWork,
    val workoutRules: WorkoutRules,
    val isTraining: Boolean,
    val sharing: WorkoutSharing,
    val snackbar: @Composable () -> Unit,
) {
    val open = pages.open
    val history = (read as? LogRead.Told)?.history

    // One that the gym no longer has goes by its id.
    fun movement(id: String): Movement = program.movement(id) ?: Movement(id, id, Equipment.Other)

    fun askToDelete(weight: DayWeight) = pages.ask(LogQuestion.DeleteWeighIn("${weight.day}", weight.kg))
}

private val LogPlace.numbers: Numbers
    @Composable get() = numbers(programWork.store.limits)

private val LogPlace.weights: Numbers
    @Composable get() {
        val locale = LocalConfiguration.current.locales[0]
        val decimals = work.store.weights.decimals
        return remember(locale, decimals) { Numbers(locale, decimals) }
    }

// The log's own place in the room.
@Composable
internal fun LogTab(place: LogPlace, scroll: LazyListState, above: List<@Composable () -> Unit> = emptyList()) {
    val pages = place.pages
    val weights = place.weights

    when (val read = place.read) {
        LogRead.Waiting -> LoadingPage()
        LogRead.Unread -> Box(Modifier.fillMaxSize(), Alignment.Center) { NotRead(place.work::readAgain) }
        is LogRead.Told -> {
            val history = read.history

            LogList(
                remember(history, place.open.pages) { history.page(place.open.pages) },
                history.today,
                history.isWhole,
                place.isTraining,
                scroll,
                weights,
                LogActs(
                    onWorkout = { pages.openWorkout(it.id) },
                    onBest = { pages.openRecord(it.movement.id, marked = it.workout) },
                    onWeight = { pages.correct(it, weights.load(it.kg)) },
                    onBodyweight = pages::openBodyweight,
                    onShare = { place.sharing.work.share(it.id) },
                    onDiscard = { pages.ask(LogQuestion.Discard(it.id, it.countOfSets)) },
                    onDelete = place::askToDelete,
                    onOlder = pages::showOlder,
                ),
                above,
            )
        }
    }
}

// Over the foot of the log for as long as some of it is on its way, or until the person closes it.
@Composable
internal fun WaitLine(place: LogPlace, line: SnackbarHostState) {
    val words = stringResource(R.string.history_needs_a_connection)
    val isWhole = place.history?.isWhole
    val isTold = isWhole == false && !place.open.isWaitKnown

    LaunchedEffect(isTold, words) {
        if (!isTold) return@LaunchedEffect

        line.showSnackbar(words, withDismissAction = true, duration = SnackbarDuration.Indefinite)
        place.pages.knowWait(true)
    }
    // Another account may bring another log, which has a line of its own.
    LaunchedEffect(isWhole) { if (isWhole == true) place.pages.knowWait(false) }
}

@Composable
internal fun WeighInButton(place: LogPlace, scroll: LazyListState) {
    val history = place.history ?: return
    val isAtTop by remember(scroll) { derivedStateOf { !scroll.canScrollBackward } }

    FloatingButton(
        stringResource(R.string.weigh_in),
        Design.drawable.monitor_weight,
        isUnfolded = isAtTop,
        onClick = { place.pages.weighIn(history.today) },
    )
}

@Composable
internal fun LogWorkoutPage(place: LogPlace) {
    val id = whileOpen(place.open.workout) ?: return
    val pages = place.pages
    val history = place.history
    val shown = history?.let { remember(it, id) { it.workout(id) } }

    // One that is being discarded here stays in sight until its page has closed.
    val last = whileOpen(shown)
    val discard = LogAct.Discard(id)
    val isLeaving = place.open.workout == null || place.work.underWay == discard || place.work.answer?.act == discard
    val finished = shown ?: last.takeIf { isLeaving }

    when {
        finished != null && history != null -> FinishedWorkoutPage(
            finished,
            history.today,
            place.numbers,
            FinishedWorkoutActs(
                onRecord = { pages.openRecord(it.id) },
                onFix = { movement, set -> pages.fix(movement.id, set) },
                onDelete = { movement, set ->
                    pages.ask(LogQuestion.DeleteSet(id, set.id, set.number, movement.name, set.lift))
                },
                onShare = { place.sharing.work.share(id) },
                onDiscard = { pages.ask(LogQuestion.Discard(id, finished.workout.countOfSets)) },
                onBack = pages::goBack,
            ),
            // A sheet has it at its own foot.
            snackbar = if (place.open.set != null) ({}) else place.snackbar,
        )
        place.read == LogRead.Waiting || (place.read as? LogRead.Told)?.isNewest == false -> LoadingPage()
        place.read == LogRead.Unread -> ClosedPage(pages::goBack) {
            StatePage(
                StateSymbol.Unread,
                stringResource(R.string.workout_unavailable),
                words = stringResource(R.string.workout_not_read),
            ) { Button(stringResource(Design.string.try_again), place.work::readAgain, size = ButtonSize.Small) }
        }
        else -> ClosedPage(pages::goBack) { StatePage(StateSymbol.Gone, stringResource(R.string.workout_no_longer_here)) }
    }

    if (finished != null) FixSetOver(finished, place)
}

@Composable
private fun FixSetOver(finished: FinishedWorkout, place: LogPlace) {
    val draft = whileOpen(place.open.set) ?: return
    val movement = finished.movements.find { it.movement.id == draft.movement }?.movement ?: return
    val workout = finished.workout.id
    val work = place.work

    key(draft.opened.id) {
        FixSet(
            place.open.set != null,
            draft,
            movement,
            RackRules(place.programWork.store, place.workoutRules),
            isSaving = work.underWay is LogAct.Fix,
            SetActs(
                onChange = place.pages::change,
                onSave = {
                    val lift = draft.lift
                    val act = LogAct.Fix(workout, draft.opened, lift ?: draft.opened.lift, draft.note)
                    if (lift == null) work.refuse(act, WorkoutRefusal.Lift) else work.perform(act)
                },
                onDelete = { work.perform(LogAct.DeleteSet(workout, draft.opened.id)) },
                onClose = place.pages::closeSet,
            ),
            place.snackbar,
        )
    }
}

@Composable
internal fun LogRecordPage(place: LogPlace) {
    val open = whileOpen(place.open.record) ?: return
    val pages = place.pages
    val history = place.history
    if (history == null) {
        Unread(place)
        return
    }

    val recent = remember(history, open.movement) { history.record(open.movement, ChartWindow.Recent) }
    val window = open.shownWindow(recent)
    val record = remember(history, open.movement, window) {
        if (window == ChartWindow.Recent) recent else history.record(open.movement, window)
    }
    val known = place.program.movement(open.movement)

    RecordPage(
        RecordShown(place.movement(open.movement), known != null, history.isWhole, window, open.marked),
        record,
        history.today,
        place.numbers,
        RecordActs(onWindow = pages::turnRecord, onEdit = known?.let { { pages.editMovement(it) } }, onBack = pages::goBack),
        place.snackbar,
    )
}

@Composable
internal fun LogBodyweightPage(place: LogPlace) {
    val pages = place.pages
    val history = place.history
    if (history == null) {
        Unread(place)
        return
    }

    val weights = place.weights
    val window = place.open.bodyweightWindow
    BodyweightPage(
        remember(history, window) { history.bodyweight(window) },
        window,
        history.today,
        history.isWhole,
        weights,
        BodyweightActs(
            onWindow = pages::turnBodyweight,
            onCorrect = { pages.correct(it, weights.load(it.kg)) },
            onDelete = place::askToDelete,
            onBack = pages::goBack,
        ),
        snackbar = if (place.open.weighIn != null) ({}) else place.snackbar,
    )
}

// A page of the log while that is being read, or could not be.
@Composable
private fun Unread(place: LogPlace) {
    if (place.read == LogRead.Waiting) LoadingPage() else ClosedPage(place.pages::goBack) { NotRead(place.work::readAgain) }
}

@Composable
internal fun LogFormPage(place: LogPlace) {
    val form = whileOpen(place.open.form) ?: return

    MovementForm(
        form,
        onChange = place.pages::change,
        place.programWork.store,
        onDone = { form.change?.let { place.work.perform(LogAct.KeepMovement(it)) } },
        onClose = place.pages::closeForm,
        isPlanned = false,
        isSaving = place.work.underWay != null,
        place.snackbar,
    )
}

// What stands over whichever page of the log is in front: the sheet of a weigh-in or of a workout's link, and the question
// before a deletion.
@Composable
internal fun OverTheLog(place: LogPlace) {
    val draft = whileOpen(place.open.weighIn)
    val history = place.history

    if (draft != null && history != null) {
        key(draft.day.takeIf { !draft.isNew }) {
            WeighInSheet(
                place.open.weighIn != null,
                draft,
                history.today,
                place.work.store.weights,
                place.weights,
                isSaving = place.work.underWay is LogAct.Weigh,
                WeighInActs(
                    onChange = place.pages::change,
                    onSave = { place.work.perform(LogAct.Weigh(draft.date, it)) },
                    onDelete = { draft.openedKg?.let { place.askToDelete(DayWeight(draft.date, it, at = null)) } },
                    onClose = place.pages::closeWeighIn,
                ),
                place.snackbar,
            )
        }
    }

    history?.let { WorkoutLinkSheet(place.sharing, it.today) }
    place.open.question?.let { Question(it, place) }
}

@Composable
private fun Question(question: LogQuestion, place: LogPlace) {
    val close = place.pages::closeQuestion

    fun yes(act: LogAct) {
        close()
        place.work.perform(act)
    }

    when (question) {
        is LogQuestion.Discard -> DiscardQuestion(question.countOfSets, onNo = close) { yes(LogAct.Discard(question.workout)) }

        is LogQuestion.DeleteWeighIn -> {
            val kg = stringResource(R.string.kg_in_all, place.weights.load(question.kg))
            val day = logDates(place.history?.today ?: question.date).full(question.date)

            AskToDelete(stringResource(R.string.delete_weigh_in_question), kg, day, stringResource(R.string.delete_weigh_in), close) {
                yes(LogAct.DeleteWeighIn(question.date))
            }
        }

        is LogQuestion.DeleteSet -> {
            AskToDelete(
                stringResource(R.string.delete_set_question, "${question.number}"),
                question.movement,
                question.lift.words(place.numbers),
                stringResource(R.string.delete_set),
                close,
            ) { yes(LogAct.DeleteSet(question.workout, question.set)) }
        }
    }
}

@Composable
private fun AskToDelete(title: String, what: String, which: String, words: String, onNo: () -> Unit, onYes: () -> Unit) {
    Dialog(
        title,
        yes = Answer(words, destroys = true, act = onYes),
        onNo = onNo,
        text = stringResource(R.string.cannot_undo, what, which),
        no = stringResource(Design.string.cancel),
    )
}

// Closes what is done, and says what is not over the foot of the page that asked.
@Composable
internal fun LogAnswers(place: LogPlace, snacks: SnackbarHostState) {
    val pages = place.pages
    val answer = place.work.answer
    val touch = rememberTouch()
    val refusal = when (val end = answer?.end) {
        is LogEnd.Refused -> refusalWords(end.why, answer.act)
        LogEnd.NotWritten -> notWrittenWords(answer.act)
        LogEnd.Done, null -> null
    }

    LaunchedEffect(answer) {
        if (answer == null) return@LaunchedEffect

        when (val end = answer.end) {
            LogEnd.Done -> {
                if (answer.act.isFelt) touch.done()
                pages.closeAfter(answer.act)
            }
            is LogEnd.Refused -> pages.closeAfter(end.why)
            LogEnd.NotWritten -> Unit
        }
        refusal?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) }
        place.work.take(answer)
    }
}

private val LogAct.isFelt get() = this is LogAct.Weigh || this is LogAct.Fix

@Composable
private fun notWrittenWords(act: LogAct): String = when (act) {
    is LogAct.Weigh -> stringResource(R.string.weigh_in_not_saved)
    is LogAct.DeleteWeighIn -> stringResource(R.string.weigh_in_not_deleted)
    is LogAct.Discard, is LogAct.Fix, is LogAct.DeleteSet, is LogAct.KeepMovement -> stringResource(R.string.gym_not_saved)
}

@Composable
private fun refusalWords(why: WorkoutRefusal, act: LogAct): String? = when (why) {
    WorkoutRefusal.Lift -> stringResource(R.string.check_load_and_reps)
    WorkoutRefusal.LoadUnderZero -> stringResource(R.string.load_not_under_zero)
    WorkoutRefusal.Note -> stringResource(R.string.note_too_long)
    WorkoutRefusal.SetChanged, WorkoutRefusal.PlanChanged -> stringResource(R.string.changed_elsewhere)
    WorkoutRefusal.SetGone -> stringResource(R.string.set_gone)
    WorkoutRefusal.MovementName -> stringResource(R.string.name_it_to_save_it)
    // Its page says it by itself.
    WorkoutRefusal.NoLongerOpen -> null
    WorkoutRefusal.MovementLogged,
    WorkoutRefusal.Targets,
    WorkoutRefusal.TooManyMovements,
    WorkoutRefusal.AlreadyOpen,
    WorkoutRefusal.RoutineGone,
    WorkoutRefusal.RoutineChanged,
    WorkoutRefusal.Other,
    -> notWrittenWords(act)
}
