package works.windmill.gym.workout

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.ZoneId
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Touch
import works.windmill.design.acts.rememberTouch
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.LogReach
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementForm
import works.windmill.gym.routines.MovementPicker
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramStore
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.numbers

// The workout as it stands, and the work on it, which outlives the screen. Where `isRead` is false it could not be read, and
// nobody can say whether one is open. `onKeep` leads a person without an account to one, after their first workout.
class Workouts(val open: Workout?, val work: WorkoutWork, val isRead: Boolean = true, val onKeep: (() -> Unit)? = null)

// Everything that the pages of a workout share, from the room's side.
internal class WorkoutPlace(
    val workouts: Workouts,
    val pages: WorkoutPages,
    val program: Program,
    val programWork: ProgramWork,
    val notice: WorkoutNotice?,
    val snackbar: @Composable () -> Unit,
    private val touch: Touch,

    // Where a receipt leads that is done with. The workout has left its page by then.
    val onReceipt: (workout: String, AfterReceipt) -> Unit,

    // None where the room has no Coach.
    val onCoach: (() -> Unit)? = null,

    // Has Coach build a routine from a program on paper. None where nobody can be asked.
    private val onWrittenProgram: (() -> Unit)? = null,
) {
    val work = workouts.work
    val open = pages.open
    val rules = RackRules(programWork.store, work.store)

    // The workout that was opened, as long as it is under way.
    val workout = workouts.open?.takeIf { it.id == open.workout }

    // The workout whose end has been written. Until then it is still the one that is open.
    val finished = open.finished?.takeIf { it != workouts.open?.id }

    val isShown = open.isShown && finished == null

    // The screen stays lit for as long as this holds, over the workout's other pages too.
    val isInFront = isShown && workout != null

    // Whether Coach can be asked something now.
    val asksCoach = onWrittenProgram != null

    // Whoever has neither a routine nor a workout yet may have a program on paper. Nobody can say so before all is here.
    val offersToBuild
        get() = asksCoach && program.routines.isEmpty() && when (program.logReach) {
            LogReach.NotReadYet, LogReach.NotWhole -> false
            LogReach.Whole -> program.movements.all { program.lastSet(it.id) == null }
        }

    // Whether the bar over the tabs stands for one. It does too where none could be read, for there may be one.
    val isUnderWay = workouts.open != null || !workouts.isRead

    fun show() {
        val under = workouts.open
        if (under == null) {
            pages.showUnread()
            return
        }

        pages.openWorkout(under)
        tellFrom(under, isHidden = false)
    }

    fun hide() {
        workout?.let { tellFrom(it, isHidden = true) }
        pages.hide()
    }

    private fun tellFrom(workout: Workout, isHidden: Boolean) {
        val at = pages.open.movement
        val rack = pages.open.racks[at]?.takeIf { it.number == workout.movement(at)?.current?.number }
        val dialled = rack?.lift?.let { NewSet(checkNotNull(at), rack.number, it) }

        work.tell(workout.id, Place(at, isHidden), dialled)
    }

    // The workout steps aside for it.
    fun buildRoutine() {
        pages.closePicker()
        hide()
        onWrittenProgram?.invoke()
    }

    fun leaveReceipt(workout: String, way: AfterReceipt) {
        pages.close()
        onReceipt(workout, way)
    }

    fun goBack() {
        when {
            finished != null -> pages.close()
            open.form != null -> pages.closeForm()
            open.picking != null -> pages.closePicker()
            open.plan != null -> pages.closePlan()
            else -> hide()
        }
    }

    fun turnTo(movement: String) {
        if (movement != open.movement) touch.step()
        pages.turnTo(movement)
        workout?.let { tellFrom(it, isHidden = false) }
    }

    fun dial(movement: String, rack: RackDraft?) {
        pages.change(movement, rack)
        workout?.let { tellFrom(it, isHidden = false) }
    }

    fun perform(act: Act.Within) {
        open.workout?.let { work.perform(act, it) }
    }

    // Takes a movement for the place that it was looked for.
    fun take(movement: Movement, isNew: Boolean) {
        when (open.picking) {
            Picking.Next -> perform(Act.Add(movement, isNew))
            Picking.Swap -> {
                val plan = open.plan
                val swapped = workout?.movement(open.movement)?.plan
                val opened = plan?.opened ?: swapped ?: return
                perform(Act.Swap(opened, plan?.plan ?: opened, movement, isNew))
            }
            null -> Unit
        }
    }
}

@Composable
internal fun RackPage(place: WorkoutPlace) {
    val pages = place.pages
    val work = place.work
    val open = place.open
    var asksToDiscard by rememberSaveable { mutableStateOf(false) }

    // A workout that is being discarded or finished here stays in sight until its page has closed.
    val last = whileOpen(place.workout)
    val isLeaving = !open.isShown || work.underWay.endsWorkout || work.answer?.act.endsWorkout
    val workout = place.workout ?: last.takeIf { isLeaving }
    val shown = when {
        workout != null -> Shown.Open(workout)
        !place.workouts.isRead -> Shown.Unread
        else -> Shown.Over
    }

    WorkoutPage(
        shown,
        open.movement,
        open.racks,
        isFinishing = work.underWay == Act.Finish,
        place.rules,
        WorkoutActs(
            onList = pages::list,
            onFinish = {
                pages.finish()
                place.perform(Act.Finish)
            },
            onHide = place::hide,
            onCoach = place.onCoach,
            onDiscard = { asksToDiscard = true },
            onReadAgain = work::readAgain,
            onMovement = MovementActs(
                onEditSets = pages::editPlan,
                onSwap = {
                    pages.turnTo(it.id)
                    pages.pick(Picking.Swap)
                },
                onAdd = { pages.pick(Picking.Next) },
                onEdit = { pages.editMovement(it.movement) },
            ),
            // The page also turns by itself, to where the person was led already.
            onTurn = { if (it != open.movement) place.turnTo(it) },
            onFix = pages::fix,
            onRack = place::dial,
            onLog = { movement, rack ->
                val lift = rack.lift
                val act = Act.Log(NewSet(movement.id, rack.number, lift ?: Lift(0.0, 0)))
                if (lift == null) work.refuse(act, WorkoutRefusal.Lift) else place.perform(act)
            },
        ),
        place.notice,
        // A sheet has it at its own foot.
        snackbar = if (open.isListing || open.set != null) ({}) else place.snackbar,
    )

    if (workout == null) return
    SheetsOver(workout, place)

    if (asksToDiscard) {
        DiscardQuestion(workout.countOfSets, onNo = { asksToDiscard = false }) {
            asksToDiscard = false
            place.perform(Act.Discard)
        }
    }
}

private val Act?.endsWorkout get() = this == Act.Finish || this == Act.Discard

@Composable
private fun SheetsOver(workout: Workout, place: WorkoutPlace) {
    val pages = place.pages
    val work = place.work
    val open = place.open

    WorkoutList(
        open.isListing,
        workout.movements,
        open.movement,
        isBusy = work.underWay != null,
        ListActs(
            onOpen = { place.turnTo(it.id) },
            onAdd = { pages.pick(Picking.Next) },
            onEdit = { pages.editMovement(it.movement) },
            onMove = { movement, to -> place.perform(Act.Move(movement, to)) },
            onRemove = { place.perform(Act.Remove(it.id)) },
            onClose = pages::closeList,
        ),
        place.notice,
        place.snackbar,
    )

    val draft = whileOpen(open.set) ?: return
    val lifted = workout.movement(draft.movement)?.movement ?: return
    key(draft.opened.id) {
        FixSet(
            open.set != null,
            draft,
            lifted,
            place.rules,
            isSaving = work.underWay is Act.Fix,
            SetActs(
                onChange = pages::change,
                onSave = {
                    val lift = draft.lift
                    val act = Act.Fix(draft.opened, lift ?: draft.opened.lift, draft.note)
                    if (lift == null) work.refuse(act, WorkoutRefusal.Lift) else place.perform(act)
                },
                onDelete = { place.perform(Act.Delete(draft.opened.id)) },
                onClose = pages::closeSet,
            ),
            place.snackbar,
        )
    }
}

@Composable
internal fun DiscardQuestion(countOfSets: Int, onNo: () -> Unit, onYes: () -> Unit) {
    Dialog(
        title = stringResource(R.string.discard_workout_question),
        yes = Answer(stringResource(R.string.discard), destroys = true, act = onYes),
        onNo = onNo,
        text = when (countOfSets) {
            0 -> stringResource(R.string.deletes_workout)
            else -> counted(R.plurals.deletes_workout_and_sets, countOfSets)
        },
        no = stringResource(Design.string.cancel),
    )
}

@Composable
internal fun PlanPage(place: WorkoutPlace) {
    val draft = whileOpen(place.open.plan) ?: return
    val pages = place.pages

    EditSets(
        draft,
        place.program.lastSet(draft.movement.id),
        place.programWork.store,
        isBusy = place.work.underWay is Act.Change,
        PlanActs(
            onChange = pages::change,
            onSave = { place.perform(Act.Change(draft.opened, draft.plan)) },
            onSwap = { pages.pick(Picking.Swap) },
            onRemove = { place.perform(Act.Remove(draft.movement.id)) },
            onClose = pages::closePlan,
        ),
        place.snackbar,
    )
}

@Composable
internal fun NextMovementPage(place: WorkoutPlace) {
    val picking = whileOpen(place.open.picking) ?: return
    val workout = whileOpen(place.workout)
    val scope = rememberCoroutineScope()
    val swapped = whileOpen(place.open.plan?.movement ?: workout?.movement(place.open.movement)?.movement)

    MovementPicker(
        place.program,
        numbers(place.programWork.store.limits),
        isInRoutine = { workout?.movement(it.id) != null },
        onPick = { place.take(it, isNew = false) },
        onNew = { name ->
            scope.launch {
                place.programWork.minted(ProgramStore::newMovementId)?.let { place.pages.createMovement(Movement(it, name, Equipment.Barbell)) }
            }
        },
        onBack = place.pages::closePicker,
        place.snackbar,
        title = when (picking) {
            Picking.Next -> stringResource(R.string.next_movement)
            Picking.Swap -> stringResource(R.string.swap_named, swapped?.name.orEmpty())
        },
        onBuildRoutine = place::buildRoutine.takeIf { picking == Picking.Next && place.offersToBuild },
    )
}

@Composable
internal fun WorkoutFormPage(place: WorkoutPlace) {
    val form = whileOpen(place.open.form) ?: return

    MovementForm(
        form,
        onChange = place.pages::change,
        place.programWork.store,
        onDone = {
            val change = form.change
            if (form.isAdding) place.take(form.movement, isNew = true) else if (change != null) place.perform(Act.KeepMovement(change))
        },
        onClose = place.pages::closeForm,
        isPlanned = false,
        isSaving = place.work.underWay != null,
        place.snackbar,
        stays = form.isAdding,
    )
}

private sealed interface ReceiptRead {
    data object Waiting : ReceiptRead

    data object Unread : ReceiptRead

    data class Told(val receipt: Receipt) : ReceiptRead
}

@Composable
internal fun FinishedPage(place: WorkoutPlace) {
    val id = whileOpen(place.finished) ?: return
    val pages = place.pages
    val work = place.work
    val isFinishing = work.underWay == Act.Finish
    val scope = rememberCoroutineScope()
    var read by retain(id) { mutableStateOf<ReceiptRead>(ReceiptRead.Waiting) }

    LaunchedEffect(id, isFinishing) {
        if (!isFinishing) read = work.store.receipt(id)?.let(ReceiptRead::Told) ?: ReceiptRead.Unread
    }

    when (val now = read) {
        ReceiptRead.Waiting -> LoadingPage()

        ReceiptRead.Unread -> ClosedPage(pages::close) {
            NotRead { scope.launch { read = work.store.receipt(id)?.let(ReceiptRead::Told) ?: ReceiptRead.Unread } }
        }

        is ReceiptRead.Told -> {
            val saving = if (place.open.hasRoutineChanged) Saving.RoutineChanged else now.receipt.saving
            val savesFirst = place.open.savesPlan && saving == Saving.Offered
            val leave = { way: AfterReceipt ->
                if (savesFirst) work.perform(Act.SaveToRoutine(way), id) else place.leaveReceipt(id, way)
            }

            ReceiptPage(
                now.receipt,
                saving,
                place.open.savesPlan,
                leaving = (work.underWay as? Act.SaveToRoutine)?.leadsTo,
                today = work.store.now().atZone(ZoneId.systemDefault()).toLocalDate(),
                place.programWork.store.limits,
                ReceiptActs(
                    onSaves = pages::savePlan,
                    onKeep = place.workouts.onKeep,
                    onCoach = { leave(AfterReceipt.Coach) }.takeIf { place.asksCoach },
                    onDone = { leave(AfterReceipt.Log) },
                ),
                place.snackbar,
            )
        }
    }
}

// The workout under way, seen from the room's three places. A tap leads back into it.
@Composable
internal fun UnderWayBar(workouts: Workouts, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val open = workouts.open
    val name = when {
        open == null -> stringResource(R.string.workout)
        else -> open.routine ?: stringResource(R.string.free_workout)
    }
    val says = if (open == null) name else stringResource(R.string.workout_in_progress, name)

    Surface(
        onOpen,
        modifier.fillMaxWidth().padding(horizontal = Space.side),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
        Row(
            Modifier.heightIn(min = 56.dp).padding(horizontal = Space.side, vertical = Space.close),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(Design.drawable.exercise), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Text(
                name,
                Modifier.weight(1f).padding(horizontal = Space.line).semantics { contentDescription = says },
                overflow = TextOverflow.Ellipsis,
                maxLines = 2,
                style = MaterialTheme.typography.titleMedium,
            )
            open?.let { WorkoutTime(it, workouts.work.store) }
        }
    }
}

// Closes what is done, and says what is not over the foot of the page that asked.
@Composable
internal fun WorkoutAnswers(place: WorkoutPlace, snacks: SnackbarHostState, onStarted: () -> Unit) {
    val pages = place.pages
    val answer = place.work.answer
    val touch = rememberTouch()
    val refusal = when (val outcome = answer?.outcome) {
        is Outcome.Refused -> refusalWords(outcome.why, answer.act, place)
        Outcome.NotWritten -> notWrittenWords(answer.act)
        is Outcome.Made, null -> null
    }

    LaunchedEffect(place.workouts.isRead) { if (place.workouts.isRead) pages.look(place.workouts.open) }

    val walkedTo = place.workout?.place?.movement
    val isTelling = place.work.isTelling
    LaunchedEffect(walkedTo, isTelling) { if (!isTelling) walkedTo?.let(pages::follow) }

    // A set of the movement whose sets are being edited was logged outside the app. What was typed stays for its person.
    val overtaken = place.open.plan?.movement?.takeIf { place.workout?.movement(it.id)?.mayChange == false }
    val overtakenWords = overtaken?.let { stringResource(R.string.movement_logged_now, it.name) }
    LaunchedEffect(overtaken?.id) { overtakenWords?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) } }

    // Android may have ended the app between Finish and its answer. A workout that is open yet goes on.
    val finishing = pages.open.finished
    val goesOn = finishing != null && finishing == place.workouts.open?.id && place.work.underWay == null && answer == null
    LaunchedEffect(goesOn) { if (goesOn) pages.unfinish() }

    LaunchedEffect(answer) {
        if (answer == null) return@LaunchedEffect

        when (val outcome = answer.outcome) {
            is Outcome.Made -> {
                if (answer.act.isFelt) touch.done()
                pages.closeAfter(answer.act, outcome.workout, place.workouts.open)
                if (answer.act is Act.Start) onStarted()
                if (answer.act is Act.SaveToRoutine) place.onReceipt(outcome.workout, answer.act.leadsTo)
            }
            is Outcome.Refused -> {
                pages.closeAfter(answer.act, outcome.why, place.workouts.open)
                if (outcome.why == WorkoutRefusal.AlreadyOpen) onStarted()
            }
            Outcome.NotWritten -> if (answer.act == Act.Finish) pages.unfinish()
        }
        refusal?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) }
        place.work.take(answer)
    }
}

// A workout that is finished is felt as its receipt arrives.
private val Act.isFelt get() = this is Act.Log || this is Act.Fix || this is Act.SaveToRoutine

@Composable
private fun notWrittenWords(act: Act): String =
    stringResource(if (act is Act.SaveToRoutine) R.string.routine_not_saved else R.string.gym_not_saved)

@Composable
private fun refusalWords(why: WorkoutRefusal, act: Act, place: WorkoutPlace): String? = when (why) {
    WorkoutRefusal.Lift -> stringResource(R.string.check_load_and_reps)
    WorkoutRefusal.LoadUnderZero -> stringResource(R.string.load_not_under_zero)
    WorkoutRefusal.Note -> stringResource(R.string.note_too_long)
    WorkoutRefusal.SetChanged -> stringResource(R.string.check_current_set)
    WorkoutRefusal.SetGone -> stringResource(R.string.set_gone)
    WorkoutRefusal.MovementLogged -> stringResource(R.string.movement_logged_stays)
    WorkoutRefusal.PlanChanged -> stringResource(R.string.workout_changed_elsewhere)
    WorkoutRefusal.Targets -> stringResource(R.string.check_target)
    WorkoutRefusal.TooManyMovements -> counted(R.plurals.most_movements, place.programWork.store.limits.movements)
    WorkoutRefusal.MovementName -> stringResource(R.string.name_it_to_save_it)
    WorkoutRefusal.AlreadyOpen -> stringResource(R.string.finish_open_workout_first)
    // Its page says it by itself.
    WorkoutRefusal.NoLongerOpen -> null
    WorkoutRefusal.RoutineGone -> stringResource(R.string.routine_gone_not_started)
    // The receipt says it in the place of its switch.
    WorkoutRefusal.RoutineChanged -> null
    WorkoutRefusal.Other -> notWrittenWords(act)
}
