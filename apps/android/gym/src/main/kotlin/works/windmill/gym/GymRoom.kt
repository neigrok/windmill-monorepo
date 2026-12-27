package works.windmill.gym

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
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
import works.windmill.design.theme.wideWindow
import works.windmill.gym.routines.DeletionQuestion
import works.windmill.gym.routines.EditorActs
import works.windmill.gym.routines.MovementForm
import works.windmill.gym.routines.MovementPicker
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramStore
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.RoutineEditor
import works.windmill.gym.routines.RoutineList
import works.windmill.gym.routines.RoutinePage
import works.windmill.gym.routines.RoutinePages
import works.windmill.gym.routines.counted

// The program as it stands, and the work on it, which outlives the screen.
class Gym(val program: Program, val work: ProgramWork)

private enum class GymTab(@StringRes val title: Int, @DrawableRes val symbol: Int, @DrawableRes val filledSymbol: Int) {
    Routines(R.string.routines, Design.drawable.list_alt, Design.drawable.list_alt_filled),
    Log(R.string.the_log, Design.drawable.calendar_month, Design.drawable.calendar_month_filled),
    Coach(R.string.coach, Design.drawable.forum, Design.drawable.forum_filled),
}

private enum class GymPage { Tabs, Routine, Editor, Picker, Form }

// The three places, and over them a routine, its editor, the movements to choose from and a movement's form. Until there is
// a program its place is empty.
@Composable
fun GymRoom(menu: @Composable () -> Unit, gym: Gym? = null) {
    val pages = rememberSaveable(saver = RoutinePages.Saver) { RoutinePages() }
    // Held above both, so the place a person is in stays as the program comes.
    var chosen by rememberSaveable { mutableIntStateOf(GymTab.Routines.ordinal) }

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

    PageStack(
        pages = listOfNotNull(
            GymPage.Tabs,
            GymPage.Routine.takeIf { open.routine != null },
            GymPage.Editor.takeIf { open.draft != null },
            GymPage.Picker.takeIf { open.isPicking },
            GymPage.Form.takeIf { open.form != null },
        ),
        onBack = {
            when {
                open.form != null -> pages.closeForm()
                open.isPicking -> pages.closePicker()
                open.draft != null -> pages.closeEditor()
                open.routine != null -> pages.closeAll()
            }
        },
    ) { page ->
        when (page) {
            GymPage.Tabs -> Tabs(
                chosen,
                onChoose = { chosen = it },
                menu,
                onNew = { scope.launch { gym.work.minted(ProgramStore::newRoutineId)?.let(pages::create) } },
                snackbar = snackbar,
            ) { RoutineList(gym.program.routines, onOpen = { pages.openRoutine(it.id) }, onDelete = gym.work::ask) }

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
        }
    }
}

// What a page shows. One that has just been closed is still seen for a moment, and shows what it showed last.
@Composable
private fun <T : Any> whileOpen(shown: T?): T? {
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
// the other two, and from them out of the room. What stands in the others comes with steps 13 and 27 of android.md §12.
@Composable
private fun Tabs(
    chosen: Int,
    onChoose: (Int) -> Unit,
    menu: @Composable () -> Unit,
    onNew: (() -> Unit)? = null,
    snackbar: @Composable () -> Unit = {},
    routines: @Composable () -> Unit = {},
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

            PageStack(
                pages = listOf(GymTab.Routines, GymTab.entries[chosen]).distinct(),
                onBack = { onChoose(GymTab.Routines.ordinal) },
                modifier = Modifier.weight(1f).consumeWindowInsets(besideTabs),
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
                ) { inside ->
                    Box(Modifier.padding(inside)) { if (tab == GymTab.Routines) routines() }
                }
            }

            if (!wide) TabBar(tabs, chosen, onChoose)
        }
    }
}
