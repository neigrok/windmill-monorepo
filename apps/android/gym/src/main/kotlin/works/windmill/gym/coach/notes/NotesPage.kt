package works.windmill.gym.coach.notes

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SwipedRow
import works.windmill.design.state.LoadingPage
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.Note
import works.windmill.gym.coach.NoteHint
import works.windmill.gym.coach.Notes
import works.windmill.gym.coach.Read
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.routines.ScrollWhileDragging
import works.windmill.gym.routines.dragged
import works.windmill.gym.routines.drags
import works.windmill.gym.routines.rememberDragging
import works.windmill.gym.workout.NotRead

internal class NotesActs(
    val onOpen: (Note) -> Unit,
    val onNew: (NoteHint?) -> Unit,
    val onMove: (note: String, below: String?) -> Unit,
    val onDelete: (String) -> Unit,
    val onReadAgain: () -> Unit,
    val onBack: () -> Unit,
)

// What the person wants Coach to remember, the weightiest first.
@Composable
internal fun NotesPage(read: Read<Notes>, acts: NotesActs, snackbar: @Composable () -> Unit) {
    PageColumn(
        bar = { TopBar(stringResource(R.string.notes), lead = { BackButton(acts.onBack) }) },
        snackbar = snackbar,
    ) { inside ->
        Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
            when (read) {
                Read.Waiting -> LoadingPage()
                Read.Unread -> NotRead(acts.onReadAgain)
                is Read.Told -> NoteRows(read.value, acts)
            }
        }
    }
}

@Composable
private fun NoteRows(notes: Notes, acts: NotesActs) {
    val scroll = rememberLazyListState()
    // As the finger has moved them, until what is kept comes back.
    var order by remember(notes) { mutableStateOf(notes.all) }

    fun moved(id: String, to: Int): List<Note> {
        val others = order.filter { it.id != id }
        return others.take(to) + order.filter { it.id == id } + others.drop(to)
    }

    fun keep(id: String) {
        val at = order.indexOfFirst { it.id == id }
        if (at != notes.all.indexOfFirst { it.id == id }) acts.onMove(id, order.getOrNull(at - 1)?.id)
    }

    fun move(id: String, to: Int) {
        order = moved(id, to)
        keep(id)
    }

    val dragging = rememberDragging(
        scroll,
        canPass = { key -> order.any { it.id == key } },
        onDrop = { keep(it as String) },
    ) { held, passed -> order = moved(held as String, to = order.indexOfFirst { it.id == passed }) }
    ScrollWhileDragging(dragging)

    val hints = if (notes.isWhole && order.isEmpty()) NoteHint.entries else emptyList()
    val below = if (notes.hasRoom) 1 else 0

    LazyColumn(
        Modifier.fillMaxSize().fade(scroll),
        scroll,
        contentPadding = PaddingValues(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
    ) {
        item("who reads them") { QuietLine(stringResource(R.string.agents_read_notes)) }
        if (!notes.isWhole) item("still syncing") { QuietLine(stringResource(R.string.history_needs_a_connection)) }

        itemsIndexed(order, key = { _, note -> note.id }) { at, note ->
            val isHeld = dragging.held == note.id

            Box(Modifier.then(if (isHeld) Modifier else Modifier.animateItem()).dragged(dragging, note.id).padding(bottom = RowGap)) {
                NoteRow(
                    note,
                    if (isHeld) RowPlace.Lifted else RowPlace.at(at, order.size + below),
                    onOpen = { acts.onOpen(note) },
                    onUp = if (at > 0) ({ move(note.id, at - 1) }) else null,
                    onDown = if (at < order.lastIndex) ({ move(note.id, at + 1) }) else null,
                    onDelete = { acts.onDelete(note.id) },
                    handle = Modifier.drags(dragging, note.id),
                )
            }
        }

        itemsIndexed(hints, key = { _, hint -> hint.name }) { at, hint ->
            ListRow(
                RowWords(hint.words()),
                Modifier.padding(bottom = RowGap),
                RowVoice.Quiet,
                RowPlace.at(at, hints.size + below),
                RowActs(onTap = { acts.onNew(hint) }),
            )
        }

        if (notes.hasRoom) {
            item("add") {
                val place = if (order.isEmpty() && hints.isEmpty()) RowPlace.Alone else RowPlace.Bottom
                ActRow(stringResource(R.string.add_a_note), Design.drawable.add, place, onTap = { acts.onNew(null) }, Modifier.animateItem())
            }
        } else {
            item("full") { QuietLine(stringResource(R.string.ten_notes_of_ten)) }
        }
    }
}

@Composable
internal fun NoteHint.words(): String = when (this) {
    NoteHint.Manner -> stringResource(R.string.note_on_manner)
    NoteHint.Goal -> stringResource(R.string.note_on_goal)
}

// Without a way up or down the note stands first or last.
@Composable
private fun NoteRow(
    note: Note,
    place: RowPlace,
    onOpen: () -> Unit,
    onUp: (() -> Unit)?,
    onDown: (() -> Unit)?,
    onDelete: () -> Unit,
    handle: Modifier,
) {
    var isHeld by rememberSaveable { mutableStateOf(false) }
    val spoken = listOfNotNull(
        onUp?.let { stringResource(R.string.move_up) to it },
        onDown?.let { stringResource(R.string.move_down) to it },
        stringResource(R.string.delete_coach_note) to onDelete,
    )

    SwipedRow(place, onAway = onDelete, comesBack = true) {
        ListRow(
            RowWords(note.title, note.body.lineSequence().firstOrNull()?.ifBlank { null }, shortened = true),
            Modifier.semantics {
                customActions = spoken.map { (words, act) ->
                    CustomAccessibilityAction(words) {
                        act()
                        true
                    }
                }
            },
            RowVoice.Body,
            place,
            RowActs(onOpen, onHold = { isHeld = true }),
            trail = {
                Box(handle.size(48.dp), Alignment.Center) {
                    Icon(painterResource(Design.drawable.drag_handle), contentDescription = null)
                }
            },
        )
    }

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        val closing = { act: () -> Unit ->
            {
                isHeld = false
                act()
            }
        }

        MenuItem(stringResource(R.string.edit), closing(onOpen), Design.drawable.edit)
        onUp?.let { MenuItem(stringResource(R.string.move_up), closing(it), Design.drawable.arrow_upward) }
        onDown?.let { MenuItem(stringResource(R.string.move_down), closing(it), Design.drawable.arrow_downward) }
        MenuItem(stringResource(R.string.delete_coach_note), closing(onDelete), Design.drawable.delete, destroys = true)
    }
}
