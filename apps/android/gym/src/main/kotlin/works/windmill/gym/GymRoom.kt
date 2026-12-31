package works.windmill.gym

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ShortNavigationBarDefaults
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.WideNavigationRailDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.BroughtWords
import works.windmill.coach.CoachStands
import works.windmill.coach.FieldKey
import works.windmill.coach.PartsInSight
import works.windmill.coach.PhotoPage
import works.windmill.coach.R as OfCoach
import works.windmill.coach.TalkPlace
import works.windmill.coach.field.rememberPhotoSources
import works.windmill.coach.openTalk
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.rememberTouch
import works.windmill.design.bars.Tab
import works.windmill.design.bars.TabBadge
import works.windmill.design.bars.TabBar
import works.windmill.design.bars.TabRail
import works.windmill.design.bars.TopBar
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.pages.PageFrame
import works.windmill.design.pages.PageStack
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.wideWindow
import works.windmill.gym.coach.Coach
import works.windmill.gym.coach.CoachBarActs
import works.windmill.gym.coach.CoachHistory
import works.windmill.gym.coach.CoachOverWorkout
import works.windmill.gym.coach.CoachPages
import works.windmill.gym.coach.CoachPlace
import works.windmill.gym.coach.CoachReviewPage
import works.windmill.gym.coach.CoachTab
import works.windmill.gym.coach.CoachTabFoot
import works.windmill.gym.coach.OverCoach
import works.windmill.gym.coach.greets
import works.windmill.gym.coach.gymCoachWords
import works.windmill.gym.coach.notes.CoachNotePage
import works.windmill.gym.coach.notes.CoachNotesPage
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.coach.proposalRows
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
import works.windmill.gym.log.WaitLine
import works.windmill.gym.log.WeighInButton
import works.windmill.gym.log.logDates
import works.windmill.gym.log.readLog
import works.windmill.gym.nottaken.FixWorkoutPage
import works.windmill.gym.nottaken.NotTaken
import works.windmill.gym.nottaken.NotTakenAnswers
import works.windmill.gym.nottaken.NotTakenList
import works.windmill.gym.nottaken.NotTakenPages
import works.windmill.gym.nottaken.NotTakenPickerPage
import works.windmill.gym.nottaken.NotTakenPlace
import works.windmill.gym.nottaken.NotTakenWorkoutPage
import works.windmill.gym.nottaken.notTakenRows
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
import works.windmill.gym.routines.numbers
import works.windmill.gym.workout.Act
import works.windmill.gym.workout.AfterReceipt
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
// without `logs` none that is over can be seen. What the account `refused` is told until it is closed.
class Gym(
    val program: Program,
    val work: ProgramWork,
    val workouts: Workouts? = null,
    val logs: Logs? = null,
    val coach: Coach? = null,
    val notTaken: NotTaken? = null,
    val refused: RefusedChange? = null,
    val closeRefused: suspend () -> Boolean = { true },
)

private enum class GymTab(@StringRes val title: Int, @DrawableRes val symbol: Int, @DrawableRes val filledSymbol: Int) {
    Routines(R.string.routines, Design.drawable.list_alt, Design.drawable.list_alt_filled),
    Log(R.string.the_log, Design.drawable.calendar_month, Design.drawable.calendar_month_filled),
    Coach(OfCoach.string.coach, Design.drawable.forum, Design.drawable.forum_filled),
}

private enum class GymPage {
    Tabs, LogWorkout, Bodyweight, Record, LogForm, NotTakenList, NotTakenWorkout, FixWorkout, NotTakenPicker, Routine, Editor, Picker,
    Form, Rack, Sets, NextMovement, WorkoutForm, Receipt,
    CoachOverWorkout, CoachHistory, CoachReview, CoachNotes, CoachNote, CoachPhoto,
}

// The places, and over them the pages of the log or a routine, its editor, the movements to choose from and a
// movement's form, and over all that the workout under way with pages of its own. Until there is a program its place is empty.
// A `way` from outside the app is followed once there is one, and is told to have been.
@Composable
fun GymRoom(
    menu: @Composable () -> Unit,
    gym: Gym? = null,
    notice: WorkoutNotice? = null,
    way: GymWay? = null,
    onArrived: () -> Unit = {},
    onWorkoutInFront: (Boolean) -> Unit = {},
) {
    val tabs = GymTab.entries
    val pages = rememberSaveable(saver = RoutinePages.Saver) { RoutinePages() }
    // Held above both, so the place a person is in stays as the program comes.
    var kept by rememberSaveable { mutableIntStateOf(GymTab.Routines.ordinal) }
    // It may have been kept by a version that had another place there.
    val chosen = tabs.getOrElse(kept) { GymTab.Routines }
    val choose = { tab: GymTab -> kept = tab.ordinal }
    val workoutPages = rememberSaveable(saver = WorkoutPages.Saver) { WorkoutPages() }
    val logPages = rememberSaveable(saver = LogPages.Saver) { LogPages() }
    val notTakenPages = rememberSaveable(saver = NotTakenPages.Saver) { NotTakenPages() }
    val logScroll = rememberLazyListState()
    val coachPages = rememberSaveable(saver = CoachPages.Saver) { CoachPages() }

    if (gym == null) {
        Tabs(tabs, chosen, choose, menu) { LoadingPage() }
        return
    }

    val open = pages.open
    val snacks = remember { SnackbarHostState() }
    val refusedLine = remember { SnackbarHostState() }
    val waitLine = remember { SnackbarHostState() }
    // What passes goes before what stands until it is closed.
    val snackbar = @Composable { SnackbarPlace(if (snacks.currentSnackbarData != null) snacks else refusedLine) }
    val scope = rememberCoroutineScope()

    AnswersOf(gym, pages, snacks)
    DeletionQuestion(gym.work)

    val workouts = gym.workouts
    val asksCoach = gym.coach != null && gym.coach.calls.stands != CoachStands.Absent
    val bring = { words: BroughtWords ->
        coachPages.bring(words)
        choose(GymTab.Coach)
    }
    val aboutLastWorkout = BroughtWords(stringResource(R.string.check_my_last_workout), areAsked = true)
    val aboutWrittenProgram = BroughtWords(stringResource(R.string.help_with_written_program), areAsked = false)
    val place = workouts?.let {
        WorkoutPlace(
            it,
            workoutPages,
            gym.program,
            gym.work,
            notice,
            snackbar,
            rememberTouch(),
            onReceipt = { workout, way ->
                when (way) {
                    AfterReceipt.Log -> if (gym.logs != null) {
                        choose(GymTab.Log)
                        logPages.openWorkout(workout)
                    }
                    AfterReceipt.Coach -> bring(aboutLastWorkout)
                }
            },
            onCoach = if (gym.coach != null) coachPages::openOverWorkout else null,
            onWrittenProgram = { bring(aboutWrittenProgram) }.takeIf { asksCoach },
        )
    }
    val front = workoutPages.open
    val isWorkoutInFront = front.isShown || front.finished != null
    DisposableEffect(isWorkoutInFront) {
        onWorkoutInFront(isWorkoutInFront)
        onDispose { onWorkoutInFront(false) }
    }
    val start = workouts?.let { { routine: Routine -> it.work.start(routine.id) } }
    place?.let { WorkoutAnswers(it, snacks, onStarted = { if (pages.open.draft == null) pages.closeAll() }) }

    RefusedLine(gym.refused, numbers(gym.work.store.limits), refusedLine, snacks, gym.closeRefused)

    LaunchedEffect(way) {
        val under = workouts?.open
        if (way != null) coachPages.closePages()
        when (way) {
            is GymWay.OpenWorkout -> if (under?.id == way.workout || workouts?.isRead == false) place?.show()
            is GymWay.Start -> when {
                under != null -> place?.show()
                gym.program.routines.any { it.id == way.routine } -> workouts?.work?.start(way.routine)
            }
            GymWay.Routines -> {
                choose(GymTab.Routines)
                pages.closePages()
                logPages.closePages()
                notTakenPages.closePages()
            }
            null -> return@LaunchedEffect
        }
        onArrived()
    }

    val isLogOpen = chosen == GymTab.Log || logPages.isAnyOpen || logPages.open.weighIn != null
    val isLogInSight = place?.isInFront != true && isLogOpen
    val log = if (workouts == null || gym.logs == null) {
        null
    } else {
        val read = readLog(gym.logs.log, isLogInSight)
        val isTraining = workouts.open != null
        LogPlace(read, gym.logs.work, logPages, gym.program, gym.work, workouts.work.store, isTraining, gym.logs.sharing, snackbar)
    }
    log?.let {
        LogAnswers(it, snacks)
        WaitLine(it, waitLine)
    }

    val notTaken = if (workouts == null || gym.notTaken == null) {
        null
    } else {
        NotTakenPlace(gym.notTaken, notTakenPages, gym.program, gym.work.store, workouts.work.store, snackbar)
    }
    notTaken?.let { NotTakenAnswers(it, snacks) }

    // A routine that Coach made opens over the room, for which a workout steps aside. None opens over one that is being edited.
    val leaveCoach = {
        if (coachPages.open.isOverWorkout) place?.hide()
        coachPages.leaveWorkout()
    }
    val openMade = { id: String ->
        leaveCoach()
        pages.openRoutine(id)
    }
    val create: () -> Unit = { scope.launch { gym.work.minted(ProgramStore::newRoutineId)?.let(pages::create) } }
    val isOverWorkout = place?.isShown == true && coachPages.open.isOverWorkout
    val isCoachInSight = isOverWorkout || (place?.isInFront != true && chosen == GymTab.Coach)
    val coach = gym.coach?.let {
        CoachPlace(
            it,
            coachPages,
            TalkPlace(
                it.talks,
                it.talk,
                it.calls,
                coachPages,
                FieldKey(coachPages.open.talk.conversation),
                gymCoachWords,
                rememberPhotoSources(it.talk::toQuestion),
                remember { PartsInSight() },
                snacks,
                snackbar,
            ),
            ProposalReader(gym.program, numbers(gym.work.store.limits), logDates(it.talks.today)),
            isWorkoutOpen = workouts?.open != null,
            greets(it, coachPages.open.talk, hasRoutines = gym.program.routines.isNotEmpty(), isCoachInSight),
            onBuildOwn = {
                it.work.keepSetupAnswered()
                leaveCoach()
                create()
            }.takeIf { open.draft == null },
            openMade.takeIf { open.draft == null },
        )
    }
    val isUntouched = chosen == GymTab.Routines && !pages.isAnyOpen && !logPages.isAnyOpen && place?.isInFront != true && way == null
    var isSetupAsked by rememberSaveable { mutableStateOf(false) }
    // Coach speaks first only to whoever has gone nowhere yet.
    LaunchedEffect(coach != null, isUntouched) {
        if (!isUntouched) isSetupAsked = true
        if (coach == null || isSetupAsked) return@LaunchedEffect

        val isOffered = coach.coach.work.offersSetup()
        isSetupAsked = true
        if (isOffered) choose(GymTab.Coach)
    }

    LaunchedEffect(place?.isShown) { if (place?.isShown != true) coachPages.leaveWorkout() }
    val talk = coach?.let { openTalk(it.talk, isCoachInSight) }

    PageStack(
        pages = listOfNotNull(
            GymPage.Tabs,
            GymPage.LogWorkout.takeIf { log?.open?.workout != null },
            GymPage.Bodyweight.takeIf { log?.open?.isBodyweight == true },
            GymPage.Record.takeIf { log?.open?.record != null },
            GymPage.LogForm.takeIf { log?.open?.form != null },
            GymPage.NotTakenList.takeIf { notTaken?.open?.isList == true },
            GymPage.NotTakenWorkout.takeIf { notTaken?.open?.workout != null },
            GymPage.FixWorkout.takeIf { notTaken?.open?.fix != null },
            GymPage.NotTakenPicker.takeIf { notTaken?.open?.fix?.picking != null },
            GymPage.Routine.takeIf { open.routine != null },
            GymPage.Editor.takeIf { open.draft != null },
            GymPage.Picker.takeIf { open.isPicking },
            GymPage.Form.takeIf { open.form != null },
        ) + place?.pagesOver.orEmpty() + listOfNotNull(
            GymPage.CoachOverWorkout.takeIf { coach != null && isOverWorkout },
            GymPage.CoachHistory.takeIf { coach?.open?.talk?.isHistory == true },
            GymPage.CoachReview.takeIf { coach?.open?.review != null },
            GymPage.CoachNotes.takeIf { coach?.open?.isNotes == true },
            GymPage.CoachNote.takeIf { coach?.open?.note != null },
            GymPage.CoachPhoto.takeIf { coach?.open?.talk?.photo != null },
        ),
        onBack = {
            when {
                coach != null && coachPages.isAnyOpen -> coachPages.goBack()
                place != null && place.pagesOver.isNotEmpty() -> place.goBack()
                open.form != null -> pages.closeForm()
                open.isPicking -> pages.closePicker()
                open.draft != null -> pages.closeEditor()
                open.routine != null -> pages.closeAll()
                notTakenPages.isAnyOpen -> notTakenPages.goBack()
                logPages.isAnyOpen -> logPages.goBack()
            }
        },
        modifier = if (place?.isInFront == true) Modifier.keepScreenOn() else Modifier,
    ) { page ->
        when (page) {
            GymPage.Tabs -> Tabs(
                tabs,
                chosen,
                choose,
                menu,
                onNew = create,
                // A sheet has it at its own foot.
                snackbar = when {
                    log?.open?.weighIn != null -> ({})
                    chosen == GymTab.Log && listOf(snacks, refusedLine).all { it.currentSnackbarData == null } -> ({ SnackbarPlace(waitLine) })
                    else -> snackbar
                },
                foot = { if (it == GymTab.Coach) coach?.let { coach -> CoachTabFoot(coach, talk) } },
                coachActs = { coach?.let { CoachBarActs(it) } },
                button = { if (it == GymTab.Log) log?.let { log -> WeighInButton(log, logScroll) } },
                countInLog = notTaken?.notTaken?.workouts?.size ?: 0,
                underWay = place?.takeIf { it.isUnderWay }?.let { { UnderWayBar(it.workouts, onOpen = it::show) } },
            ) { tab ->
                when (tab) {
                    GymTab.Routines ->
                        RoutineList(
                            gym.program,
                            onOpen = { pages.openRoutine(it.id) },
                            onDelete = gym.work::ask,
                            onStart = start,
                            above = coach?.let { proposalRows(it, isInSight = chosen == tab) }.orEmpty(),
                        )
                    GymTab.Log -> log?.let { LogTab(it, logScroll, above = notTaken?.let { notTakenRows(it) }.orEmpty()) }
                    GymTab.Coach -> coach?.let { CoachTab(it, talk) }
                }
            }

            GymPage.LogWorkout -> log?.let { LogWorkoutPage(it) }
            GymPage.Bodyweight -> log?.let { LogBodyweightPage(it) }
            GymPage.Record -> log?.let { LogRecordPage(it) }
            GymPage.LogForm -> log?.let { LogFormPage(it) }

            GymPage.NotTakenList -> notTaken?.let { NotTakenList(it) }
            GymPage.NotTakenWorkout -> notTaken?.let { NotTakenWorkoutPage(it) }
            GymPage.FixWorkout -> notTaken?.let { FixWorkoutPage(it) }
            GymPage.NotTakenPicker -> notTaken?.let { NotTakenPickerPage(it) }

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
                    numbers(gym.work.store.limits),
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

            GymPage.CoachOverWorkout -> if (coach != null && place != null) {
                CoachOverWorkout(coach, talk, place.workout, place.open.movement, place.work.store)
            }
            GymPage.CoachHistory -> coach?.let { CoachHistory(it) }
            GymPage.CoachReview -> coach?.let { CoachReviewPage(it) }
            GymPage.CoachNotes -> coach?.let { CoachNotesPage(it) }
            GymPage.CoachNote -> coach?.let { CoachNotePage(it) }
            GymPage.CoachPhoto -> coach?.let { PhotoPage(it.talk) }
        }
    }

    log?.let { OverTheLog(it) }
    coach?.let { OverCoach(it) }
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

// Closes what is kept or deleted, and says what is not over the foot of the page that asked.
@Composable
private fun AnswersOf(gym: Gym, pages: RoutinePages, snacks: SnackbarHostState) {
    val answer = gym.work.answer
    val touch = rememberTouch()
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
            is ProgramWork.Answer.Saved -> {
                touch.done()
                if (pages.open.draft?.id == answer.routine) pages.closeSaved()
            }
            is ProgramWork.Answer.Deleted ->
                if (answer.routine == pages.open.routine || answer.routine == pages.open.draft?.id) pages.closeAll()
            is ProgramWork.Answer.NotSaved, ProgramWork.Answer.NotDeleted ->
                refusal?.let { snacks.showSnackbar(it, duration = SnackbarDuration.Long) }
            null -> if (wasKept) pages.closeSaved()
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

// The places, named at the foot, or at the side of a wide window. The routines are the first: Back leads to them from
// the others, and from them out of the room.
@Composable
private fun Tabs(
    tabs: List<GymTab>,
    chosen: GymTab,
    onChoose: (GymTab) -> Unit,
    menu: @Composable () -> Unit,
    onNew: (() -> Unit)? = null,
    snackbar: @Composable () -> Unit = {},
    foot: @Composable (GymTab) -> Unit = {},
    coachActs: @Composable RowScope.() -> Unit = {},
    button: @Composable (GymTab) -> Unit = {},
    countInLog: Int = 0,
    underWay: (@Composable () -> Unit)? = null,
    content: @Composable (GymTab) -> Unit = {},
) {
    val waiting = if (countInLog == 0) null else TabBadge(countInLog, counted(R.plurals.need_you, countInLog))
    val named = tabs.map { Tab(stringResource(it.title), it.symbol, it.filledSymbol, waiting.takeIf { _ -> it == GymTab.Log }) }
    val wide = wideWindow

    Row {
        if (wide) TabRail(named, tabs.indexOf(chosen), { onChoose(tabs[it]) }, header = menu)

        Column(Modifier.weight(1f)) {
            val besideTabs = if (wide) {
                WideNavigationRailDefaults.windowInsets.only(WindowInsetsSides.Start)
            } else {
                ShortNavigationBarDefaults.windowInsets.only(WindowInsetsSides.Bottom)
            }
            val overFoot = if (underWay == null) WindowInsets() else WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)

            // What stands under the places is their foot, which the keyboard covers before it lifts what is typed.
            var footHeight by remember { mutableIntStateOf(0) }

            PageStack(
                pages = listOf(GymTab.Routines, chosen).distinct(),
                onBack = { onChoose(GymTab.Routines) },
                modifier = Modifier.weight(1f).consumeWindowInsets(besideTabs.union(overFoot)),
            ) { tab ->
                PageFrame(
                    bar = {
                        TopBar(stringResource(tab.title), lead = if (wide) null else menu) {
                            if (tab == GymTab.Routines && onNew != null) {
                                IconButton(Design.drawable.add, stringResource(R.string.new_routine), onNew)
                            }
                            if (tab == GymTab.Coach) coachActs()
                        }
                    },
                    modifier = Modifier
                        .wrapContentWidth()
                        .widthIn(max = ColumnWidth)
                        .then(if (tab == GymTab.Coach) Modifier.consumeWindowInsets(WindowInsets(bottom = footHeight)).imePadding() else Modifier),
                    foot = { foot(tab) },
                    snackbar = snackbar,
                    button = { button(tab) },
                ) { inside -> Box(Modifier.padding(inside)) { content(tab) } }
            }

            Column(Modifier.onSizeChanged { footHeight = it.height }) {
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
                if (!wide) TabBar(named, tabs.indexOf(chosen), { onChoose(tabs[it]) })
            }
        }
    }
}
