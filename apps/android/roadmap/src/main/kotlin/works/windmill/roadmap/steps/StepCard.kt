package works.windmill.roadmap.steps

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.Swipe
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.roadmap.R
import works.windmill.roadmap.board.OwnStepActs
import works.windmill.roadmap.board.openedLine
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.OwnLink
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.Subtask
import works.windmill.roadmap.progress
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.stepTitle

private const val NOTE_LINES = 4

// A pasted address is tidied before it is kept, so more than the store takes may be typed.
internal const val LONGEST_ADDRESS = 4_096

// What stands on the card, from the top down.
private sealed interface CardItem {
    data object Note : CardItem

    data class Link(val link: OwnLink) : CardItem

    data class Part(val subtask: Subtask) : CardItem

    data object NewLine : CardItem
}

// The person's own card: their note, their links, their subtasks, and a place for the next one. A swipe or a held finger
// deletes a line at once, and the note asks first, since its words stand nowhere else.
internal fun LazyListScope.stepCard(
    page: StepPage,
    writing: StepWriting,
    acts: OwnStepActs,
    opensLink: (StepLink) -> Unit,
    onDeleteNote: () -> Unit,
) {
    val edit = writing.edit
    val hasNote = edit.note.text.isNotBlank() || edit.note.typed != null || writing.focus.isEditing(StepField.Note)
    val target = edit.target
    val beside = page.beside.takeIf { !edit.isGone }
    val links = beside?.links.orEmpty()
    val subtasks = beside?.subtasks.orEmpty()

    // One that is renamed has the line in its own place, and where that is gone it stands where a new one does.
    val isRenaming = links.any { target == LineTarget.OfOwnLink(it.id) } || subtasks.any { target == LineTarget.OfSubtask(it.id) }
    val card = listOfNotNull(CardItem.Note.takeIf { hasNote }) +
        links.map(CardItem::Link) +
        subtasks.map(CardItem::Part) +
        listOfNotNull(CardItem.NewLine.takeIf { !isRenaming })

    items(card.size, key = { at ->
        when (val item = card[at]) {
            CardItem.Note -> "note"
            is CardItem.Link -> "link ${item.link.id}"
            is CardItem.Part -> "subtask ${item.subtask.id}"
            CardItem.NewLine -> "new line"
        }
    }) { at ->
        val place = RowPlace.at(at, card.size)
        val change = { change: StepChange -> acts.change(page.step.row.id, change) }

        Column(Modifier.animateItem().padding(top = if (at == 0) Space.group else 0.dp).cardGround(at, card.size)) {
            when (val item = card[at]) {
                CardItem.Note -> NoteRow(page, writing, acts, place, onDeleteNote)

                is CardItem.Link -> if (target == LineTarget.OfOwnLink(item.link.id)) LineRow(writing, place) else {
                    CardRow(
                        place,
                        onRename = { edit.rename(item.link); writing.focus.start(StepField.Line) }.takeIf { edit.line.typed == null },
                        onDelete = { change(StepChange.DeleteOwnLink(item.link.id)) },
                    ) { hold -> LinkRow(item.link.link, place, onTap = { opensLink(item.link.link) }, hold) }
                }

                is CardItem.Part -> if (target == LineTarget.OfSubtask(item.subtask.id)) LineRow(writing, place) else {
                    CardRow(
                        place,
                        onRename = { edit.rename(item.subtask); writing.focus.start(StepField.Line) }.takeIf { edit.line.typed == null },
                        onDelete = { change(StepChange.DeleteSubtask(item.subtask.id)) },
                    ) { hold ->
                        SubtaskRow(item.subtask, place, onTap = { change(StepChange.TickSubtask(item.subtask.id, !item.subtask.isDone)) }, hold)
                    }
                }

                CardItem.NewLine -> LineRow(writing, place)
            }
        }
    }

    // Everybody who has the link reads the rest of the step.
    if (page.link != null) item("only you") { OnlyYou() }
}

@Composable
private fun OnlyYou() {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier.padding(horizontal = Space.side, vertical = Space.close),
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(Design.drawable.lock_filled), contentDescription = null, Modifier.size(16.dp), quiet)
        Text(stringResource(R.string.only_you), color = quiet, style = MaterialTheme.typography.bodyMedium)
    }
}

// The lines of the card lie on one ground, without a joint between them.
@Composable
private fun Modifier.cardGround(at: Int, count: Int): Modifier {
    val round = MaterialTheme.shapes.large
    val none = CornerSize(0.dp)
    val shape = round.copy(
        topStart = if (at == 0) round.topStart else none,
        topEnd = if (at == 0) round.topEnd else none,
        bottomEnd = if (at == count - 1) round.bottomEnd else none,
        bottomStart = if (at == count - 1) round.bottomStart else none,
    )

    return background(MaterialTheme.colorScheme.surfaceContainerLow, shape)
}

// A line of the card at rest, with what a held finger and a swipe do.
@Composable
private fun CardRow(place: RowPlace, onRename: (() -> Unit)?, onDelete: () -> Unit, row: @Composable (Hold) -> Unit) {
    val rename = stringResource(R.string.rename)
    val delete = stringResource(R.string.delete)
    val acts = listOfNotNull(onRename?.let { LineAct(rename, Design.drawable.edit, act = it) }) +
        LineAct(delete, Design.drawable.delete, destroys = true, act = onDelete)

    ActedRow(place, acts, row)
}

// What a person can do to a row besides tapping it.
internal class LineAct(val words: String, val symbol: Int, val destroys: Boolean = false, val act: () -> Unit)

// How a row opens the menu of its acts, and names them for TalkBack.
internal class Hold(val says: String, val spoken: Modifier, val act: () -> Unit)

// The acts of a row open under a held finger, and a swipe to the left does the one that destroys.
@Composable
internal fun ActedRow(place: RowPlace, acts: List<LineAct>, row: @Composable (Hold) -> Unit) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val spoken = Modifier.semantics {
        customActions = acts.map { CustomAccessibilityAction(it.words) { it.act(); true } }
    }

    Box {
        SwipedRow(
            place,
            fromStart = null,
            fromEnd = acts.find(LineAct::destroys)?.let { Swipe(it.words, it.symbol, destroys = true, act = it.act) },
        ) { row(Hold(stringResource(R.string.open_menu), spoken) { isMenuOpen = true }) }

        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, minWidth = 176.dp, atEnd = true) {
            for (act in acts) {
                MenuItem(
                    act.words,
                    onClick = {
                        isMenuOpen = false
                        act.act()
                    },
                    symbol = act.symbol,
                    destroys = act.destroys,
                )
            }
        }
    }
}

@Composable
private fun NoteRow(page: StepPage, writing: StepWriting, acts: OwnStepActs, place: RowPlace, onDeleteNote: () -> Unit) {
    val edit = writing.edit
    val says = stringResource(R.string.step_note)

    if (writing.focus.isEditing(StepField.Note) || edit.note.typed != null) {
        ListRow(place, voice = RowVoice.Body) {
            OpenField(
                edit.note.field,
                says,
                MaterialTheme.typography.bodyLarge,
                writing.limits.note,
                writing.focus.of(StepField.Note),
            )
        }
        return
    }

    var isOpen by rememberSaveable { mutableStateOf(false) }
    val words = noteWords(page.beside.noteBlocks, addressOpener { acts.work.refuse(Refusal.NothingOpens) })
    val delete = LineAct(stringResource(R.string.delete_note), Design.drawable.delete, destroys = true, act = onDeleteNote)

    ActedRow(place, listOf(delete)) { hold ->
        val start = { writing.focus.start(StepField.Note) }
        ListRow(place, hold.spoken.semantics { stateDescription = says }, RowVoice.Body, RowActs(start, hold.says, hold.act)) {
            FoldedText(words, lines = if (isOpen) null else NOTE_LINES, onOpen = { isOpen = true })
        }
    }
}

@Composable
private fun SubtaskRow(subtask: Subtask, place: RowPlace, onTap: () -> Unit, hold: Hold) {
    val colours = MaterialTheme.colorScheme

    ListRow(
        RowWords(subtask.label),
        hold.spoken.semantics {
            role = Role.Checkbox
            toggleableState = ToggleableState(subtask.isDone)
        },
        voice = if (subtask.isDone) RowVoice.Quiet else RowVoice.Body,
        place = place,
        acts = RowActs(onTap, hold.says, hold.act),
        lead = {
            if (subtask.isDone) {
                Icon(painterResource(Design.drawable.check_box_filled), contentDescription = null, tint = colours.primary)
            } else {
                Icon(painterResource(Design.drawable.check_box_outline_blank), contentDescription = null, tint = colours.onSurfaceVariant)
            }
        },
    )
}

// Stands as far from the words that a row sets itself as from the others.
@Composable
internal fun CardSymbol(symbol: Int, tint: Color) {
    Icon(painterResource(symbol), contentDescription = null, Modifier.padding(end = if (largeText) 0.dp else Space.hair), tint)
}

// A link by its name, or by the site it leads to.
@Composable
internal fun LinkRow(link: StepLink, place: RowPlace, onTap: () -> Unit, hold: Hold? = null) {
    val accent = MaterialTheme.colorScheme.primary

    ListRow(
        place,
        hold?.spoken ?: Modifier,
        RowVoice.Body,
        RowActs(onTap, hold?.says, hold?.act),
        lead = { CardSymbol(Design.drawable.link, accent) },
    ) { Text(link.name, color = accent, style = MaterialTheme.typography.bodyLarge) }
}

// The line that is being written: a new subtask, a link in its place, or one of those that stand under another name. Next
// on the keyboard saves it and begins the next one, and on an empty line it is done.
@Composable
private fun LineRow(writing: StepWriting, place: RowPlace) {
    val edit = writing.edit
    val limits = writing.limits
    val (hint, longest) = when (edit.target) {
        LineTarget.NewSubtask, is LineTarget.OfSubtask -> R.string.new_subtask to limits.subtask
        LineTarget.NewLink -> R.string.new_link to LONGEST_ADDRESS
        is LineTarget.OfOwnLink -> R.string.link_title to limits.linkTitle
    }
    val isWritten = writing.focus.isEditing(StepField.Line) || edit.line.typed != null
    val symbol = when (edit.target) {
        LineTarget.NewSubtask -> if (isWritten) Design.drawable.check_box_outline_blank else Design.drawable.check_box_dotted
        is LineTarget.OfSubtask -> Design.drawable.check_box_outline_blank
        LineTarget.NewLink, is LineTarget.OfOwnLink -> Design.drawable.link
    }

    ListRow(
        place,
        voice = RowVoice.Body,
        lead = { CardSymbol(symbol, MaterialTheme.colorScheme.onSurfaceVariant) },
    ) {
        Column {
            OpenField(
                edit.line.field,
                stringResource(hint),
                MaterialTheme.typography.bodyLarge,
                longest,
                writing.focus.of(StepField.Line),
                isName = true,
                onNext = KeyboardActionHandler {
                    if (edit.line.typed == null) writing.focus.stop() else if (edit.isLineReady) {
                        edit.saveLine()
                        writing.focus.start(StepField.Line)
                    }
                },
            )
            edit.lineNow?.let { OvertakenLine(it) }
        }
    }
}

// The roadmap that the step stands for, how far it has come, and what keeps it from ever being done. The foot leads there.
@Composable
internal fun OpenedRoadmapRow(opened: OpenedRoadmap, page: StepPage, roadmap: String?) {
    val name = opened.title ?: stepTitle(page.step.row.title)
    val title = opened.home?.let { "$it › $name" } ?: name
    val notes = listOfNotNull(inTheWay(opened, roadmap), page.setAside?.let { markSetAside(it) })
    val counts = opened.counts?.takeIf { opened.state == OpenedState.Readable }
    val words = when {
        counts != null -> RowWords(title, meta = progress(counts))
        opened.state == OpenedState.OnItsWay -> RowWords(title)
        opened.leads -> RowWords(title, second = openedLine(opened))
        else -> RowWords(openedLine(opened))
    }

    Column {
        ListRow(
            words,
            voice = RowVoice.Body,
            place = RowPlace.Bare,
            lead = { Icon(painterResource(Design.drawable.stacks), contentDescription = null) },
        )
        if (counts != null && counts.total > 0) DoneBar(counts.done.toFloat() / counts.total)
        if (notes.isNotEmpty()) QuietLine(notes.joinToString(" "))
    }
}

@Composable
private fun inTheWay(opened: OpenedRoadmap, roadmap: String?): String? = when (opened.state) {
    OpenedState.Readable -> if (opened.counts?.total == 0) stringResource(R.string.empty_is_not_done) else null
    OpenedState.LoopsBack -> stringResource(R.string.never_completes, roadmapTitle(roadmap))
    OpenedState.Missing -> stringResource(R.string.opened_not_found)
    OpenedState.OnItsWay -> null
}

@Composable
private fun markSetAside(relocks: Int): String =
    if (relocks == 0) stringResource(R.string.mark_set_aside) else counted(R.plurals.mark_set_aside_relocks, relocks)

// The row over it says the same in words, so TalkBack passes it.
@Composable
private fun DoneBar(done: Float) {
    LinearProgressIndicator(
        progress = { done },
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.side)
            .clearAndSetSemantics {},
        drawStopIndicator = {},
    )
}
