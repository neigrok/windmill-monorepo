package works.windmill.gym.routines

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.log.logDates

// What a person does in the editor beyond typing and ordering.
class EditorActs(
    val onSave: () -> Unit,
    val onClose: () -> Unit,
    val onAdd: () -> Unit,
    val onLine: (at: Int) -> Unit,
    val onDelete: () -> Unit,
)

// A routine as it is made or changed: its name, its movements in their order, and its end. Nothing is kept before Save,
// which asks for a name where a new one has none, and leaving with changes asks.
@Composable
fun RoutineEditor(
    draft: RoutineDraft,
    onChange: (RoutineDraft) -> Unit,
    program: Program,
    store: ProgramStore,
    isSaving: Boolean,
    acts: EditorActs,
    snackbar: @Composable () -> Unit = {},
) {
    val scroll = rememberLazyListState()
    val now by rememberUpdatedState(draft)
    val change by rememberUpdatedState(onChange)
    val fault = store.nameFault(draft.name, draft.opened?.name)
    var asksForName by rememberSaveable { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val keys = lineKeys(draft.lines)
    val trainings = remember(program, draft.id) { program.trainings(draft.id) }
    val dates = logDates(program.today)
    val dragging = rememberDragging(scroll, canPass = { it in keys }) { held, passed ->
        change(now.withLineMoved(keys.indexOf(held), keys.indexOf(passed)))
    }

    val leave = asksBeforeLeaving(draft.isChanged, stringResource(R.string.discard_routine_changes), acts.onClose)
    ScrollWhileDragging(dragging)

    val save = {
        if (fault == NameFault.Missing) {
            asksForName = true
            scope.launch { scroll.animateScrollToItem(0) }
        } else {
            acts.onSave()
        }
    }

    PageColumn(
        bar = {
            TopBar(
                stringResource(if (draft.isNew) R.string.new_routine else R.string.edit_routine),
                lead = { CloseButton(leave) },
            ) {
                FormVerb(R.string.save, { save() }, isReady = draft.isChanged && fault != NameFault.TooLong, isWorking = isSaving)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            state = scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            item("name") {
                NameField(
                    draft.name,
                    onName = {
                        if (it != now.name) asksForName = false
                        change(now.copy(name = it))
                    },
                    label = stringResource(R.string.routine_name),
                    fault = fault.takeUnless { it == NameFault.Missing && draft.isNew && !asksForName },
                    longest = store.limits.nameLength,
                    takesFocus = draft.isNew,
                )
            }

            if (draft.lines.isNotEmpty()) {
                item("movements") { SectionHead(stringResource(R.string.movements), voice = HeadVoice.Quiet) }
            }

            itemsIndexed(draft.lines, key = { at, _ -> keys[at] }) { at, line ->
                val key = keys[at]
                val held = dragging.held == key

                Box(
                    Modifier
                        .then(if (held) Modifier else Modifier.animateItem())
                        .dragged(dragging, key)
                        .padding(bottom = RowGap),
                ) {
                    EditedLine(
                        line,
                        draft.movement(line.movement, program),
                        numbers(store.limits),
                        place = if (held) RowPlace.Lifted else RowPlace.at(at, draft.lines.size + 1),
                        LineActs(
                            onEdit = { acts.onLine(at) },
                            onUp = if (at > 0) ({ change(now.withLineMoved(at, at - 1)) }) else null,
                            onDown = if (at < draft.lines.lastIndex) ({ change(now.withLineMoved(at, at + 1)) }) else null,
                            onRemove = { change(now.withoutLine(at)) },
                        ),
                        handle = Modifier.drags(dragging, key),
                    )
                }
            }

            item("add") {
                AddMovement(
                    place = if (draft.lines.isEmpty()) RowPlace.Bare else RowPlace.Bottom,
                    isPossible = draft.lines.size < store.limits.movements,
                    onAdd = acts.onAdd,
                    modifier = Modifier.animateItem().padding(top = if (draft.lines.isEmpty()) Space.close else 0.dp),
                )
            }

            when (program.logReach) {
                // The history comes above the way to delete, so that waits for it, and nothing moves under a finger.
                LogReach.NotReadYet -> Unit
                LogReach.NotWhole, LogReach.Whole -> {
                    if (trainings.isNotEmpty()) {
                        item("history") {
                            SectionHead(stringResource(R.string.routine_history), Modifier.animateItem(), voice = HeadVoice.Quiet)
                        }
                    }

                    itemsIndexed(trainings, key = { _, training -> "training ${training.workout}" }) { at, training ->
                        ListRow(
                            RowWords(dates.full(training.day), training.words),
                            Modifier.animateItem().padding(bottom = RowGap),
                            voice = RowVoice.Body,
                            place = RowPlace.at(at, trainings.size),
                        )
                    }

                    if (!draft.isNew) {
                        item("delete") {
                            ActRow(
                                stringResource(R.string.delete_routine),
                                Design.drawable.delete,
                                RowPlace.Alone,
                                acts.onDelete,
                                Modifier.animateItem().padding(top = Space.side),
                                destroys = true,
                            )
                        }
                    }
                }
            }
        }
    }
}

// 13 sets · 4 movements
private val Training.words: String
    @Composable get() = "${counted(R.plurals.count_of_sets, countOfSets)} · ${counted(R.plurals.count_of_movements, countOfMovements)}"

// A movement may stand in a routine twice, so its row is known by the movement and which of them it is.
private fun lineKeys(lines: List<PlanLine>): List<String> {
    val seen = mutableMapOf<String, Int>()

    return lines.map { line ->
        val nth = seen.merge(line.movement, 1, Int::plus)
        "line ${line.movement} $nth"
    }
}

// Without a way up or down the row stands first or last.
private class LineActs(val onEdit: () -> Unit, val onUp: (() -> Unit)?, val onDown: (() -> Unit)?, val onRemove: () -> Unit)

@Composable
private fun EditedLine(
    line: PlanLine,
    movement: Movement?,
    numbers: Numbers,
    place: RowPlace,
    acts: LineActs,
    handle: Modifier,
) {
    var menuOpen by rememberSaveable { mutableStateOf(false) }
    val moves = listOfNotNull(
        acts.onUp?.let { stringResource(R.string.move_up) to it },
        acts.onDown?.let { stringResource(R.string.move_down) to it },
    )
    val spoken = moves + (stringResource(R.string.remove_movement) to acts.onRemove)

    SwipedRow(place, onAway = acts.onRemove) {
        PlanRow(
            line,
            movement,
            numbers,
            place,
            Modifier.semantics {
                customActions = spoken.map { (words, act) ->
                    CustomAccessibilityAction(words) {
                        act()
                        true
                    }
                }
            },
            acts = RowActs(
                // A movement that is unknown here can be moved and removed, but nobody can say what it is.
                onTap = { if (movement != null) acts.onEdit() },
                holdSays = null,
                onHold = { menuOpen = true },
            ),
        ) {
            Box(handle.size(48.dp), Alignment.Center) {
                Icon(painterResource(Design.drawable.drag_handle), contentDescription = null)
            }
        }
    }

    Menu(menuOpen, onDismiss = { menuOpen = false }, atEnd = true) {
        val closing = { act: () -> Unit ->
            {
                menuOpen = false
                act()
            }
        }

        if (movement != null) {
            MenuItem(stringResource(R.string.edit_movement), closing(acts.onEdit), Design.drawable.edit)
        }
        acts.onUp?.let { MenuItem(stringResource(R.string.move_up), closing(it), Design.drawable.arrow_upward) }
        acts.onDown?.let { MenuItem(stringResource(R.string.move_down), closing(it), Design.drawable.arrow_downward) }
        MenuItem(stringResource(R.string.remove_movement), closing(acts.onRemove), Design.drawable.delete, destroys = true)
    }
}

@Composable
private fun AddMovement(place: RowPlace, isPossible: Boolean, onAdd: () -> Unit, modifier: Modifier = Modifier) {
    ActRow(stringResource(R.string.add_movement), Design.drawable.add, place, onAdd, modifier, isPossible = isPossible)
}

// Something to do that stands in a list as one of its rows.
@Composable
internal fun ActRow(
    words: String,
    symbol: Int,
    place: RowPlace,
    onTap: () -> Unit,
    modifier: Modifier = Modifier,
    destroys: Boolean = false,
    isPossible: Boolean = true,
    ink: Color = if (destroys) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
) {
    ListRow(
        place = place,
        modifier = modifier.alpha(if (isPossible) 1f else RESTING),
        voice = RowVoice.Body,
        acts = if (isPossible) RowActs(onTap) else null,
        lead = { Icon(painterResource(symbol), contentDescription = null, Modifier.padding(end = Space.hair), tint = ink) },
    ) { Text(words, color = ink, style = MaterialTheme.typography.bodyLarge) }
}

// The one act of a form, at the end of its bar.
@Composable
internal fun FormVerb(words: Int, onClick: () -> Unit, isReady: Boolean, isWorking: Boolean = false) {
    val focus = LocalFocusManager.current

    Button(
        stringResource(words),
        onClick = {
            focus.clearFocus()
            onClick()
        },
        style = ButtonStyle.Text,
        size = ButtonSize.Small,
        state = when {
            isWorking -> ButtonState.Working
            isReady -> ButtonState.Enabled
            else -> ButtonState.Disabled
        },
    )
}

// The name of a routine or a movement. How much of it is taken shows once little is left.
@Composable
internal fun NameField(
    name: String,
    onName: (String) -> Unit,
    label: String,
    fault: NameFault?,
    longest: Int,
    takesFocus: Boolean,
) {
    val words = rememberTextFieldState(name)
    val typed by rememberUpdatedState(onName)
    val focus = LocalFocusManager.current
    val requester = remember { FocusRequester() }
    var isNewHere by rememberSaveable { mutableStateOf(takesFocus) }
    val length = name.trim().let { it.codePointCount(0, it.length) }

    LaunchedEffect(words) { snapshotFlow { words.text.toString() }.collect { typed(it) } }
    LaunchedEffect(Unit) {
        if (isNewHere) requester.requestFocus()
        isNewHere = false
    }

    Field(
        words,
        label,
        modifier = Modifier.focusRequester(requester),
        support = if (length * 5 >= longest * 4) "$length/$longest" else null,
        error = when (fault) {
            NameFault.Missing -> stringResource(R.string.name_it_to_save_it)
            NameFault.TooLong -> counted(R.plurals.count_of_characters, longest)
            null -> null
        },
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Done),
        onKeyboardAction = { focus.clearFocus() },
    )
}

// What the cross and Back do: they leave at once where nothing has changed, and ask first where something has.
@Composable
internal fun asksBeforeLeaving(isChanged: Boolean, question: String, onLeave: () -> Unit): () -> Unit {
    var isAsking by rememberSaveable { mutableStateOf(false) }

    BackHandler(isChanged) { isAsking = true }

    if (isAsking) {
        Dialog(
            title = question,
            yes = Answer(stringResource(R.string.discard), destroys = true) {
                isAsking = false
                onLeave()
            },
            onNo = { isAsking = false },
            no = stringResource(R.string.keep_editing),
        )
    }

    return { if (isChanged) isAsking = true else onLeave() }
}
