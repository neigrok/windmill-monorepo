package works.windmill.gym

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ShortNavigationBarDefaults
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.WideNavigationRailDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.Tab
import works.windmill.design.bars.TabBar
import works.windmill.design.bars.TabRail
import works.windmill.design.bars.TopBar
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.pages.PageStack
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.wideWindow
import works.windmill.gym.log.LogAnswers
import works.windmill.gym.log.LogBodyweightPage
import works.windmill.gym.log.LogFormPage
import works.windmill.gym.log.LogPages
import works.windmill.gym.log.LogPlace
import works.windmill.gym.log.LogRecordPage
import works.windmill.gym.log.LogTab
import works.windmill.gym.log.LogWorkoutPage
import works.windmill.gym.log.Logs
import works.windmill.gym.log.OverTheLog
import works.windmill.gym.log.WeighInButton
import works.windmill.gym.log.readLog
import works.windmill.gym.routines.DeletionQuestion
import works.windmill.gym.routines.EditorActs
import works.windmill.gym.routines.MovementForm
import works.windmill.gym.routines.MovementPicker
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramStore
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutineEditor
import works.windmill.gym.routines.RoutineList
import works.windmill.gym.routines.RoutinePage
import works.windmill.gym.routines.RoutinePages
import works.windmill.gym.routines.counted
import works.windmill.gym.workout.Act
import works.windmill.gym.workout.FinishedPage
import works.windmill.gym.workout.NextMovementPage
import works.windmill.gym.workout.PlanPage
import works.windmill.gym.workout.RackPage
import works.windmill.gym.workout.UnderWayBar
import works.windmill.gym.workout.WorkoutAnswers
import works.windmill.gym.workout.WorkoutFormPage
import works.windmill.gym.workout.WorkoutNotice
import works.windmill.gym.workout.WorkoutPages
import works.windmill.gym.workout.WorkoutPlace
import works.windmill.gym.workout.Workouts

// The program as it stands, and the work on it, which outlives the screen. Without `workouts` none can be started, and
// without `logs` none that is over can be seen.
class Gym(val program: Program, val work: ProgramWork, val workouts: Workouts? = null, val logs: Logs? = null)

private enum class GymTab(@StringRes val title: Int, @DrawableRes val symbol: Int, @DrawableRes val filledSymbol: Int) {
    Routines(R.string.routines, Design.drawable.list_alt, Design.drawable.list_alt_filled),
    Log(R.string.the_log, Design.drawable.calendar_month, Design.drawable.calendar_month_filled),
    Coach(R.string.coach, Design.drawable.forum, Design.drawable.forum_filled),
}

private enum class GymPage {
    Tabs, LogWorkout, Bodyweight, Record, LogForm, Routine, Editor, Picker, Form, Rack, Sets, NextMovement, WorkoutForm, Receipt
}

// The three places, and over them the pages of the log or a routine, its editor, the movements to choose from and a
// movement's form, and over all that the workout under way with pages of its own. Until there is a program its place is empty.
// A `way` from outside the app is followed once there is one, and is told to have been.
@Composable
fun GymRoom(
    menu: @Composable () -> Unit,
    gym: Gym? = null,
    notice: WorkoutNotice? = null,
    way: GymWay? = null,
    onArrived: () -> Unit = {},
) {
    val pages = rememberSaveable(saver = RoutinePages.Saver) { RoutinePages() }
    // Held above both, so the place a person is in stays as the program comes.
    var chosen by rememberSaveable { mutableIntStateOf(GymTab.Routines.ordinal) }
    val workoutPages = rememberSaveable(saver = WorkoutPages.Saver) { WorkoutPages() }
    val logPages = rememberSaveable(saver = LogPages.Saver) { LogPages() }
    val logScroll = rememberLazyListState()

    if (gym == null) {
        Tabs(chosen, onChoose = { chosen = it }, menu)
        return
    }

    val open = pages.open
    val snacks = remember { SnackbarHostState() }
    val snackbar = @Composable { SnackbarPlace(snacks) }
    val scope = rememberCoroutineScope()

    AnswersOf(gym, pages, snacks)
    DeletionQuestion(gym.work)

    val workouts = gym.workouts
    val place = workouts?.let { WorkoutPlace(it, workoutPages, gym.program, gym.work, notice, snackbar) }
    val front = workoutPages.open
    val start = workouts?.let { { routine: Routine -> it.work.start(routine.id) } }
    place?.let { WorkoutAnswers(it, snacks, onStarted = { if (pages.open.draft == null) pages.closeAll() }) }

    LaunchedEffect(way) {
        val under = workouts?.open
        when (way) {
            is GymWay.OpenWorkout -> if (under?.id == way.workout || workouts?.isRead == false) place?.show()
            is GymWay.Start -> when {
                under != null -> place?.show()
                gym.program.routines.any { it.id == way.routine } -> workouts?.work?.start(way.routine)
            }
            GymWay.Routines -> {
                chosen = GymTab.Routines.ordinal
                while (logPages.isAnyOpen) logPages.goBack()
            }
            null -> return@LaunchedEffect
        }
        onArrived()
    }

    val isLogInSight = place?.isInFront != true && (chosen == GymTab.Log.ordinal || logPages.isAnyOpen)
    val log = if (workouts == null || gym.logs == null) {
        null
    } else {
        val read = readLog(gym.logs.log, isLogInSight)
        LogPlace(read, gym.logs.work, logPages, gym.program, gym.work, workouts.work.store, workouts.open != null, snackbar)
    }
    log?.let { LogAnswers(it, snacks) }

    PageStack(
        pages = listOfNotNull(
            GymPage.Tabs,
            GymPage.LogWorkout.takeIf { log?.open?.workout != null },
            GymPage.Bodyweight.takeIf { log?.open?.isBodyweight == true },
            GymPage.Record.takeIf { log?.open?.record != null },
            GymPage.LogForm.takeIf { log?.open?.form != null },
            GymPage.Routine.takeIf { open.routine != null },
            GymPage.Editor.takeIf { open.draft != null },
            GymPage.Picker.takeIf { open.isPicking },
            GymPage.Form.takeIf { open.form != null },
        ) + place?.pagesOver.orEmpty(),
        onBack = {
            when {
                place != null && place.pagesOver.isNotEmpty() -> place.goBack()
                open.form != null -> pages.closeForm()
                open.isPicking -> pages.closePicker()
                open.draft != null -> pages.closeEditor()
                open.routine != null -> pages.closeAll()
                logPages.isAnyOpen -> logPages.goBack()
            }
        },
        modifier = if (place?.isInFront == true) Modifier.keepScreenOn() else Modifier,
    ) { page ->
        when (page) {
            GymPage.Tabs -> Tabs(
                chosen,
                onChoose = { chosen = it },
                menu,
                onNew = { scope.launch { gym.work.minted(ProgramStore::newRoutineId)?.let(pages::create) } },
                // A sheet has it at its own foot.
                snackbar = if (log?.open?.weighIn != null) ({}) else snackbar,
                button = { if (it == GymTab.Log) log?.let { log -> WeighInButton(log, logScroll) } },
                underWay = place?.takeIf { it.isUnderWay }?.let { { UnderWayBar(it.workouts, onOpen = it::show) } },
            ) { tab ->
                when (tab) {
                    GymTab.Routines ->
                        RoutineList(gym.program.routines, onOpen = { pages.openRoutine(it.id) }, onDelete = gym.work::ask, onStart = start)
                    GymTab.Log -> log?.let { LogTab(it, logScroll) }
                    GymTab.Coach -> Unit
                }
            }

            GymPage.LogWorkout -> log?.let { LogWorkoutPage(it) }
            GymPage.Bodyweight -> log?.let { LogBodyweightPage(it) }
            GymPage.Record -> log?.let { LogRecordPage(it) }
            GymPage.LogForm -> log?.let { LogFormPage(it) }

            GymPage.Routine -> whileOpen(open.routine)?.let { id ->
                val kept = gym.program.routines.find { it.id == id }
                val last = whileOpen(kept)
                // One that is being deleted here stays in sight until its page has closed.
                val isLeaving = open.routine == null || gym.work.underWay == id || gym.work.answer == ProgramWork.Answer.Deleted(id)
                val routine = if (isLeaving) last else kept

                RoutinePage(
                    routine,
                    gym.program,
                    gym.work.store.limits,
                    onEdit = { routine?.let(pages::edit) },
                    onBack = pages::closeAll,
                    snackbar = snackbar,
                    onStart = start?.let { { routine?.let(it) } },
                    isStarting = workouts?.work?.underWay == Act.Start(id),
                )
            }

            GymPage.Editor -> whileOpen(open.draft)?.let { draft ->
                RoutineEditor(
                    draft,
                    onChange = pages::change,
                    gym.program,
                    gym.work.store,
                    isSaving = gym.work.underWay == draft.id,
                    EditorActs(
                        onSave = { gym.work.save(draft) },
                        onClose = pages::closeEditor,
                        onAdd = pages::pick,
                        onLine = { at -> draft.movement(draft.lines[at].movement, gym.program)?.let { pages.openForm(it, at) } },
                        onDelete = { draft.opened?.let(gym.work::ask) },
                    ),
                    snackbar = snackbar,
                )
            }

            GymPage.Picker -> whileOpen(open.draft)?.let { draft ->
                MovementPicker(
                    gym.program,
                    isInRoutine = { draft.holds(it.id) },
                    onPick = { pages.openForm(it, line = null) },
                    onNew = { name ->
                        scope.launch { gym.work.minted(ProgramStore::newMovementId)?.let { pages.createMovement(it, name) } }
                    },
                    onBack = pages::closePicker,
                    snackbar = snackbar,
                )
            }

            GymPage.Form -> whileOpen(open.form)?.let { form ->
                MovementForm(form, onChange = pages::change, gym.work.store, onDone = pages::stageMovement, onClose = pages::closeForm)
            }

            GymPage.Rack -> place?.let { RackPage(it) }
            GymPage.Sets -> place?.let { PlanPage(it) }
            GymPage.NextMovement -> place?.let { NextMovementPage(it) }
            GymPage.WorkoutForm -> place?.let { WorkoutFormPage(it) }
            GymPage.Receipt -> place?.let { FinishedPage(it) }
        }
    }

    log?.let { OverTheLog(it) }
}

// The pages of the workout that are open, from the lowest up. A receipt stands alone.
private val WorkoutPlace.pagesOver: List<GymPage>
    get() {
        if (finished != null) return listOf(GymPage.Receipt)
        if (!isShown) return emptyList()

        return listOfNotNull(
            GymPage.Rack,
            GymPage.Sets.takeIf { open.plan != null },
            GymPage.NextMovement.takeIf { open.picking != null },
            GymPage.WorkoutForm.takeIf { open.form != null },
        )
    }

// What a page shows. One that has just been closed is still seen for a moment, and shows what it showed last.
@Composable
internal fun <T : Any> whileOpen(shown: T?): T? {
    val last = remember { arrayOfNulls<Any>(1) }
    if (shown != null) last[0] = shown

    @Suppress("UNCHECKED_CAST")
    return last[0] as T?
}

// Closes what is kept or deleted, and says what is not over the foot of the page that asked.
@Composable
private fun AnswersOf(gym: Gym, pages: RoutinePages, snacks: SnackbarHostState) {
    val answer = gym.work.answer
    val refusal = when (answer) {
        is ProgramWork.Answer.NotSaved -> refusalWords(answer.why, gym.work.store)
        ProgramWork.Answer.NotDeleted -> stringResource(R.string.routine_not_deleted)
        is ProgramWork.Answer.Saved, is ProgramWork.Answer.Deleted, null -> null
    }

    // Android may have ended the app between a new routine's save and its answer.
    val draft = pages.open.draft
    val wasKept = draft?.isNew == true && gym.work.underWay != draft.id && gym.program.routines.any { it.id == draft.id }

    LaunchedEffect(answer, wasKept) {
        when (answer) {
            is ProgramWork.Answer.Saved -> if (pages.open.draft?.id == answer.routine) pages.closeEditor()
            is ProgramWork.Answer.Deleted ->
                if (answer.routine == pages.open.routine || answer.routine == pages.open.draft?.id) pages.closeAll()
            is ProgramWork.Answer.NotSaved, ProgramWork.Answer.NotDeleted ->
                refusal?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) }
            null -> if (wasKept) pages.closeEditor()
        }
        answer?.let(gym.work::take)
    }
}

@Composable
private fun refusalWords(why: Refusal, store: ProgramStore): String = when (why) {
    Refusal.Name -> stringResource(R.string.name_it_to_save_it)
    Refusal.NoMovement -> stringResource(R.string.routine_needs_a_movement)
    Refusal.TooManyMovements -> counted(R.plurals.most_movements, store.limits.movements)
    Refusal.LoadUnderZero -> stringResource(R.string.load_not_under_zero)
    Refusal.ChangedElsewhere -> stringResource(R.string.changed_elsewhere)
    Refusal.Gone -> stringResource(R.string.routine_gone_meanwhile)
    Refusal.Targets, Refusal.Other -> stringResource(R.string.routine_not_saved)
}

// The three places, named at the foot, or at the side of a wide window. The routines are the first: Back leads to them from
// the other two, and from them out of the room. Coach comes with step 27 of android.md §12.
@Composable
private fun Tabs(
    chosen: Int,
    onChoose: (Int) -> Unit,
    menu: @Composable () -> Unit,
    onNew: (() -> Unit)? = null,
    snackbar: @Composable () -> Unit = {},
    button: @Composable (GymTab) -> Unit = {},
    underWay: (@Composable () -> Unit)? = null,
    content: @Composable (GymTab) -> Unit = {},
) {
    val tabs = GymTab.entries.map { Tab(stringResource(it.title), it.symbol, it.filledSymbol) }
    val wide = wideWindow

    Row {
        if (wide) TabRail(tabs, chosen, onChoose, header = menu)

        Column(Modifier.weight(1f)) {
            val besideTabs = if (wide) {
                WideNavigationRailDefaults.windowInsets.only(WindowInsetsSides.Start)
            } else {
                ShortNavigationBarDefaults.windowInsets.only(WindowInsetsSides.Bottom)
            }
            val overFoot = if (underWay == null) WindowInsets() else WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)

            PageStack(
                pages = listOf(GymTab.Routines, GymTab.entries[chosen]).distinct(),
                onBack = { onChoose(GymTab.Routines.ordinal) },
                modifier = Modifier.weight(1f).consumeWindowInsets(besideTabs.union(overFoot)),
            ) { tab ->
                Scaffold(
                    modifier = Modifier.wrapContentWidth().widthIn(max = ColumnWidth),
                    topBar = {
                        TopBar(stringResource(tab.title), lead = if (wide) null else menu) {
                            if (tab == GymTab.Routines && onNew != null) {
                                IconButton(Design.drawable.add, stringResource(R.string.new_routine), onNew)
                            }
                        }
                    },
                    snackbarHost = snackbar,
                    floatingActionButton = { button(tab) },
                ) { inside -> Box(Modifier.padding(inside)) { content(tab) } }
            }

            underWay?.let { bar ->
                Box(
                    Modifier
                        .fillMaxWidth()
                        .wrapContentWidth()
                        .widthIn(max = ColumnWidth)
                        .then(if (wide) Modifier.navigationBarsPadding() else Modifier)
                        .padding(vertical = Space.close),
                ) { bar() }
            }
            if (!wide) TabBar(tabs, chosen, onChoose)
        }
    }
}
