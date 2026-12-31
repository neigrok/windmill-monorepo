package works.windmill.roadmap.steps

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.WideAct
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.OwnStepActs
import works.windmill.roadmap.board.StateSymbol
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.board.openWords
import works.windmill.roadmap.board.stepActs
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.dates
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepEdit
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kindName
import works.windmill.roadmap.landed.Landings
import works.windmill.roadmap.landed.explained
import works.windmill.roadmap.stepTitle

// How many of the steps that a locked one waits for stand under its line at once, and how much of a long description does.
private const val WAITS_SHOWN = 3
internal const val DESCRIPTION_LINES = 8

// The texts of a step's page, one of which has the keyboard.
enum class StepField { Name, Description, Note, Line }

// Which text has the keyboard, and which is to take it once it is on the page.
class StepFocus(private val manager: FocusManager) {
    private val requesters = StepField.entries.associateWith { FocusRequester() }

    var focused by mutableStateOf<StepField?>(null)
        private set

    private var starting by mutableStateOf<StepField?>(null)

    fun isEditing(field: StepField) = focused == field || starting == field

    fun start(field: StepField) {
        starting = field
    }

    fun stop() {
        starting = null
        manager.clearFocus()
    }

    // The place of a text on the page.
    @Composable
    fun of(field: StepField): Modifier {
        val requester = requesters.getValue(field)
        LaunchedEffect(starting) { if (starting == field) requester.requestFocus() }

        return Modifier.focusRequester(requester).onFocusChanged {
            if (it.isFocused) {
                focused = field
                starting = null
            } else if (focused == field) {
                focused = null
            }
        }
    }
}

// What the page asks before words go that stand nowhere else, or before the note does.
private enum class Question { LetGo, LetGoAndLeave, DeleteNote, SaveWithoutNote }

// A step's page: what everyone reads of it, and under that one card of the person's own. A tap on a text edits it where it
// stands. Nothing of it is written until it is saved, and what is typed is kept until then, whatever takes the person away.
@Composable
fun StepScreen(
    step: String,
    roadmap: OpenRoadmap,
    landings: Landings,
    room: Roadmap,
    pages: RoadmapPages,
    onCopy: (String) -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val edit = openStep(roadmap, step, room.work, onGone = { pages.forgetStep(step) })
    val focus = LocalFocusManager.current.let { remember(it) { StepFocus(it) } }
    val acts = stepActs(roadmap, pages, room)
    val scroll = rememberLazyListState()
    val isNameAway by remember { derivedStateOf { scroll.firstVisibleItemIndex > 0 } }
    var question by rememberSaveable { mutableStateOf<Question?>(null) }

    val leave = {
        focus.stop()
        if (edit.asksBeforeLettingGo) question = Question.LetGoAndLeave else pages.leaveStep()
    }
    BackHandler(enabled = edit.asksBeforeLettingGo, onBack = leave)

    // A line that was opened and left as it was closes with the keyboard.
    LaunchedEffect(focus.focused) {
        if (focus.focused == null && edit.line.typed == null && edit.target != LineTarget.NewSubtask && !focus.isEditing(StepField.Line)) {
            edit.dropLine()
        }
    }

    val page = edit.page
    val name = page?.step?.row?.title
    RoomPage(
        bar = {
            TopBar(stepTitle(name).takeIf { isNameAway && page != null }, lead = { BackButton(leave) }) {
                if (page != null && !edit.isGone) StepMenu(page, acts, onHistory = pages::openHistory, onCopy)
            }
        },
        foot = {
            when {
                page == null -> Unit
                focus.focused != null || edit.isChanged -> EditBar(
                    edit,
                    isOnLine = focus.focused == StepField.Line,
                    onLetGo = {
                        val isOnLine = focus.focused == StepField.Line
                        focus.stop()
                        when {
                            isOnLine -> edit.dropLine()
                            edit.asksBeforeLettingGo -> question = Question.LetGo
                            else -> edit.letGo()
                        }
                    },
                    onSave = {
                        focus.stop()
                        if (edit.deletesNote) question = Question.SaveWithoutNote else edit.save()
                    },
                    onNote = {
                        edit.makeNote()
                        focus.start(StepField.Note)
                    },
                )
                else -> StepFoot(page.step, acts)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        if (page != null) {
            val landed = landings.ofStep(step, roadmap.landed)
            LaunchedEffect(landed) { landed.forEach { landings.tellOnPage(it, roadmap, room.work) } }

            val explained = landed.map { explained(it, dates(room.clock)) }.joinToString(" ").ifEmpty { null }
            val writing = StepWriting(edit, focus, room.work.store.limits)
            StepContent(page, explained, writing, acts, scroll, inside, onDeleteNote = { question = Question.DeleteNote })
        }
    }

    question?.let { asked ->
        Asked(
            asked,
            onNo = {
                question = null
                if (asked == Question.SaveWithoutNote) edit.note.letGo()
            },
            onYes = {
                question = null
                when (asked) {
                    Question.LetGo -> edit.letGo()
                    Question.LetGoAndLeave -> {
                        edit.letGo()
                        pages.leaveStep()
                    }
                    Question.DeleteNote -> acts.change(step, StepChange.DeleteNote)
                    Question.SaveWithoutNote -> edit.save()
                }
            },
        )
    }
}

@Composable
private fun Asked(question: Question, onNo: () -> Unit, onYes: () -> Unit) {
    val (title, yes) = when (question) {
        Question.LetGo, Question.LetGoAndLeave -> R.string.let_changes_go_question to R.string.let_changes_go
        Question.DeleteNote, Question.SaveWithoutNote -> R.string.delete_note_question to R.string.delete_note
    }

    Dialog(
        title = stringResource(title),
        yes = Answer(stringResource(yes), destroys = true, act = onYes),
        onNo = onNo,
        no = stringResource(Design.string.cancel),
    )
}

// What a text of the page is written with.
class StepWriting(val edit: StepEdit, val focus: StepFocus, val limits: Limits)

@Composable
private fun StepContent(
    page: StepPage,
    // What became of it by a sync, where that is still told.
    explained: String?,
    writing: StepWriting,
    acts: OwnStepActs,
    scroll: LazyListState,
    inside: PaddingValues,
    onDeleteNote: () -> Unit,
) {
    val folds = rememberFolds()
    val edit = writing.edit
    val opensLink = linkOpener { acts.work.refuse(Refusal.NothingOpens) }

    LazyColumn(
        Modifier.fillMaxSize().padding(inside).fade(scroll),
        scroll,
        contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.group),
    ) {
        item("name") { Name(writing) }

        if (edit.isGone) {
            item("gone") { QuietLine(stringResource(R.string.step_deleted_elsewhere)) }
        } else {
            standing(page, folds, acts)
            explained?.let { item("landed") { QuietLine(it) } }
        }

        val hasDescription = edit.description.text.isNotBlank() || edit.description.typed != null
        if (hasDescription || writing.focus.focused != null || writing.focus.isEditing(StepField.Description)) {
            item("description") { Description(writing) }
        }

        items(page.links.filter { it.opens != null }) { link -> LinkRow(link, RowPlace.Bare, onTap = { opensLink(link) }) }
        page.step.row.opens?.takeIf { !edit.isGone }?.let { opened ->
            item("roadmap") { OpenedRoadmapRow(opened, page, acts.roadmap.title) }
        }

        stepCard(page, writing, acts, opensLink, onDeleteNote)
    }
}

@Composable
private fun Name(writing: StepWriting) {
    val edit = writing.edit

    Column(Modifier.padding(horizontal = Space.side)) {
        OpenField(
            edit.name.field,
            stringResource(R.string.name_this_step),
            MaterialTheme.typography.headlineLarge,
            writing.limits.stepTitle,
            writing.focus.of(StepField.Name).semantics { heading() },
            isName = true,
            onNext = KeyboardActionHandler { writing.focus.start(StepField.Description) },
        )
        edit.nameNow?.let { OvertakenLine(it) }
    }
}

// One line has no room for two texts, so the page tells the other one, and a save puts this one in its place.
@Composable
internal fun OvertakenLine(now: String) {
    Text(
        stringResource(R.string.changed_to_elsewhere, now),
        Modifier.padding(vertical = Space.hair).semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
internal fun QuietLine(words: String) {
    Text(
        words,
        Modifier.padding(horizontal = Space.side, vertical = Space.line).semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}

// What is unfolded of the steps around one.
internal class Folds(isUnfolded: MutableState<Boolean>, showsAllWaits: MutableState<Boolean>) {
    var isUnfolded by isUnfolded
    var showsAllWaits by showsAllWaits
}

@Composable
internal fun rememberFolds() = Folds(rememberSaveable { mutableStateOf(false) }, rememberSaveable { mutableStateOf(false) })

// Where the step stands, and beneath that the steps it waits for, or all of those on both of its sides.
internal fun LazyListScope.standing(page: StepPage, folds: Folds, acts: StepActs) {
    item("line") {
        val leads = page.requires.size + page.opens.size > page.waits.size
        StandsLine(page, folds.isUnfolded, onTap = { folds.isUnfolded = !folds.isUnfolded }.takeIf { leads })
    }

    if (folds.isUnfolded) {
        beside(R.string.requires, page.requires, acts)
        beside(R.string.opens, page.opens, acts)
        return
    }

    val shown = if (folds.showsAllWaits) page.waits else page.waits.take(WAITS_SHOWN)
    items(shown, key = { "waits ${it.row.id}" }) { BesideRow(it, acts) }
    if (shown.size == page.waits.size) return

    item("more waits") {
        ListRow(
            RowWords(counted(R.plurals.more_steps, page.waits.size - shown.size)),
            place = RowPlace.Bare,
            voice = RowVoice.Quiet,
            acts = RowActs(onTap = { folds.showsAllWaits = true }),
        )
    }
}

// Where the step stands: its kind, and what it waits for, what it unlocks or what it has opened. It unfolds into the steps
// on both of its sides.
@Composable
private fun StandsLine(page: StepPage, isUnfolded: Boolean, onTap: (() -> Unit)?) {
    val row = page.step.row
    val state = stateName(page.step.state)
    val turn by animateFloatAsState(if (isUnfolded) 180f else 0f, label = "the line's arrow")

    ListRow(
        RowWords(listOfNotNull(kindName(row.kind), reason(page)).joinToString(" · ")),
        Modifier.semantics { stateDescription = state },
        voice = RowVoice.Quiet,
        place = RowPlace.Bare,
        acts = onTap?.let { RowActs(it) },
        lead = { StateSymbol(page.step.state, row.kind.hue.colour) },
        trail = onTap?.let {
            {
                val says = stringResource(if (isUnfolded) R.string.fold_steps else R.string.show_all)
                Icon(painterResource(Design.drawable.keyboard_arrow_down), says, Modifier.rotate(turn))
            }
        },
    )
}

@Composable
private fun reason(page: StepPage): String? = when (page.step.state) {
    StepState.Locked -> page.waits.singleOrNull()?.let { stringResource(R.string.needs, stepTitle(it.row.title)) }
        ?: page.waits.size.takeIf { it > 0 }?.let { counted(R.plurals.needs_steps, it) }

    StepState.UpNext -> page.step.row.unlocks?.let {
        if (it.more == 0) stringResource(R.string.unlocks, stepTitle(it.title)) else counted(R.plurals.unlocks_steps, it.more + 1)
    }

    StepState.Done -> page.opens.singleOrNull()?.let { stringResource(R.string.opened, stepTitle(it.row.title)) }
        ?: page.opens.size.takeIf { it > 0 }?.let { counted(R.plurals.opened_steps, it) }
}

@Composable
internal fun stateName(state: StepState): String = when (state) {
    StepState.UpNext -> stringResource(R.string.up_next)
    StepState.Locked -> stringResource(R.string.locked)
    StepState.Done -> stringResource(R.string.steps_done)
}

private fun LazyListScope.beside(title: Int, steps: List<PlacedStep>, acts: StepActs) {
    if (steps.isEmpty()) return

    item("head $title") { SectionHead(stringResource(title)) }
    items(steps, key = { "$title ${it.row.id}" }) { BesideRow(it, acts) }
}

// A step on one side of this one. A tap goes to it.
@Composable
private fun BesideRow(step: PlacedStep, acts: StepActs) {
    val row = step.row
    val meta = when (step.state) {
        StepState.UpNext, StepState.Done -> stateName(step.state)
        StepState.Locked -> row.toGo?.let { counted(R.plurals.to_go, it) }
    }

    ListRow(
        RowWords(stepTitle(row.title), meta = meta),
        voice = if (step.state == StepState.Done) RowVoice.Quiet else RowVoice.Body,
        place = RowPlace.Bare,
        acts = RowActs(onTap = { acts.open(row.id) }),
        lead = { StateSymbol(step.state, row.kind.hue.colour) },
    )
}

@Composable
private fun Description(writing: StepWriting) {
    val edit = writing.edit
    val style = MaterialTheme.typography.bodyLarge
    var isOpen by rememberSaveable { mutableStateOf(false) }
    val isEdited = writing.focus.isEditing(StepField.Description) || edit.description.typed != null || edit.description.text.isBlank()
    val around = Modifier.padding(horizontal = Space.side, vertical = Space.line)

    if (!isEdited) {
        val editIt = stringResource(R.string.edit_step)
        val folds = if (isOpen) null else DESCRIPTION_LINES
        val start = { writing.focus.start(StepField.Description) }

        FoldedText(
            AnnotatedString(edit.description.text),
            folds,
            onOpen = { isOpen = true },
            Modifier.fillMaxWidth().clickable(onClickLabel = editIt, onClick = start).then(around),
        )
        return
    }

    OpenField(
        edit.description.field,
        stringResource(R.string.description),
        style,
        writing.limits.description,
        around.heightIn(min = 24.dp).then(writing.focus.of(StepField.Description)),
    )
}

// What can be done to the step now, in the thumb's reach, with the way to Coach beside it, or alone where there is nothing to
// do.
@Composable
private fun StepFoot(step: PlacedStep, acts: OwnStepActs) {
    val act = footAct(step, acts)
    val coach = acts.coach

    when {
        act != null && coach != null -> Foot { WideAct({ FootButton(act) }) { coach.Round(step.row.id) } }
        act != null -> Foot { FootButton(act) }
        coach != null -> Foot { coach.Wide(step.row.id) }
    }
}

private class FootAct(@param:StringRes val words: Int, val leads: Boolean, val act: () -> Unit)

@Composable
private fun FootButton(act: FootAct) =
    Button(stringResource(act.words), act.act, Modifier.fillMaxWidth(), style = if (act.leads) ButtonStyle.Filled else ButtonStyle.Neutral)

// Tick it off, and for a moment after take that back. A step that stands for a roadmap leads there instead, however far it has
// come.
private fun footAct(step: PlacedStep, acts: OwnStepActs): FootAct? {
    val row = step.row
    val opened = row.opens
    val isNext = step.state == StepState.UpNext

    return when {
        acts.work.mark(row.id) == true -> FootAct(R.string.reset, leads = false) { acts.takeBack(row.id) }
        opened != null && !opened.leads -> FootAct(R.string.choose_roadmap, isNext) { acts.chooseRoadmap(row.id) }
        opened != null && acts.leadsInto(opened) -> FootAct(openWords(opened), isNext) { acts.goInto(opened.id) }
        isNext && opened == null -> FootAct(R.string.complete, leads = true) { acts.complete(row.id) }
        else -> null
    }
}
