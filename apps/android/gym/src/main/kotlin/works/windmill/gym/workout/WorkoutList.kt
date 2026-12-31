package works.windmill.gym.workout

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.over.Answer
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.R
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.ScrollWhileDragging
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.dragged
import works.windmill.gym.routines.drags
import works.windmill.gym.routines.equipmentSymbol
import works.windmill.gym.routines.rememberDragging

internal class ListActs(
    val onOpen: (WorkoutMovement) -> Unit,
    val onAdd: () -> Unit,
    val onEdit: (WorkoutMovement) -> Unit,
    val onMove: (movement: String, to: Int) -> Unit,
    val onRemove: (WorkoutMovement) -> Unit,
    val onClose: () -> Unit,
)

// Every movement of the workout in the order it is walked, and how far each has come. A handle moves one, and one without a
// logged set can be taken out.
@Composable
internal fun WorkoutList(
    isOpen: Boolean,
    movements: List<WorkoutMovement>,
    inFront: String?,
    isBusy: Boolean,
    acts: ListActs,
    notice: WorkoutNotice?,
    snackbar: @Composable () -> Unit,
) = BottomSheet(isOpen, acts.onClose) {
    val list = rememberLazyListState()
    val kept = movements.map { it.id }
    var order by remember { mutableStateOf(kept) }
    var asked by rememberSaveable { mutableStateOf<String?>(null) }
    val dragging = rememberDragging(
        list,
        canPass = { it in order },
        onDrop = { dropped -> if (order != kept) acts.onMove(dropped as String, order.indexOf(dropped)) },
    ) { held, passed ->
        order = order.toMutableList().apply { add(indexOf(passed), removeAt(indexOf(held))) }
    }

    // While a finger orders them they lie as it left them, and as the store has them once it has answered.
    LaunchedEffect(kept, isBusy) { if (!isBusy && dragging.held == null) order = kept }
    ScrollWhileDragging(dragging)

    SheetHead(stringResource(R.string.this_workout))
    LazyColumn(
        Modifier.weight(1f, fill = false),
        list,
        contentPadding = PaddingValues(start = Space.close, end = Space.close, bottom = Space.close),
    ) {
        itemsIndexed(order.mapNotNull { id -> movements.find { it.id == id } }, key = { _, movement -> movement.id }) { at, movement ->
            val isHeld = dragging.held == movement.id

            Box(Modifier.then(if (isHeld) Modifier else Modifier.animateItem()).dragged(dragging, movement.id)) {
                WalkedMovement(
                    movement,
                    isInFront = movement.id == inFront,
                    if (isHeld) RowPlace.Lifted else RowPlace.Bare,
                    MovementRowActs(
                        onOpen = { acts.onOpen(movement) },
                        onEdit = { acts.onEdit(movement) },
                        onUp = if (at > 0) ({ acts.onMove(movement.id, at - 1) }) else null,
                        onDown = if (at < order.lastIndex) ({ acts.onMove(movement.id, at + 1) }) else null,
                        onRemove = if (movement.mayChange) ({ asked = movement.id }) else null,
                    ),
                    handle = Modifier.drags(dragging, movement.id),
                )
            }
        }
        item("add") { ActRow(stringResource(R.string.add_movement), Design.drawable.add, RowPlace.Bare, acts.onAdd) }
        if (notice?.isOff == true) item("notice") { NoticeOffRow(notice.onShow) }
    }
    snackbar()

    movements.find { it.id == asked }?.let { movement ->
        RemoveQuestion(movement.movement, onNo = { asked = null }) {
            asked = null
            acts.onRemove(movement)
        }
    }
}

@Composable
internal fun RemoveQuestion(movement: Movement, onNo: () -> Unit, onYes: () -> Unit) {
    Dialog(
        title = stringResource(R.string.remove_question, movement.name),
        yes = Answer(stringResource(R.string.remove_movement), destroys = true, act = onYes),
        onNo = onNo,
        no = stringResource(Design.string.cancel),
    )
}

// Without a way up or down the row stands first or last, and one that stays cannot be removed.
private class MovementRowActs(
    val onOpen: () -> Unit,
    val onEdit: () -> Unit,
    val onUp: (() -> Unit)?,
    val onDown: (() -> Unit)?,
    val onRemove: (() -> Unit)?,
)

private class NamedAct(val words: String, val symbol: Int, val destroys: Boolean = false, val act: () -> Unit)

@Composable
private fun WalkedMovement(movement: WorkoutMovement, isInFront: Boolean, place: RowPlace, acts: MovementRowActs, handle: Modifier) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val logged = movement.logged.size
    val planned = movement.plannedSets
    val tally = when (planned) {
        null -> counted(R.plurals.count_of_sets, logged)
        else -> stringResource(R.string.one_of_all, "$logged", "$planned")
    }
    val spokenTally = if (planned == null) tally else pluralStringResource(R.plurals.sets_of_all, planned, "$logged", "$planned")
    val choices = listOfNotNull(
        NamedAct(stringResource(R.string.edit_movement), Design.drawable.edit, act = acts.onEdit),
        acts.onUp?.let { NamedAct(stringResource(R.string.move_up), Design.drawable.arrow_upward, act = it) },
        acts.onDown?.let { NamedAct(stringResource(R.string.move_down), Design.drawable.arrow_downward, act = it) },
        acts.onRemove?.let { NamedAct(stringResource(R.string.remove_movement), Design.drawable.delete, destroys = true, act = it) },
    )

    val row = @Composable {
        ListRow(
            RowWords(movement.movement.name, meta = tally),
            Modifier.semantics {
                contentDescription = "${movement.movement.name}, $spokenTally"
                selected = isInFront
                customActions = choices.map { choice ->
                    CustomAccessibilityAction(choice.words) {
                        choice.act()
                        true
                    }
                }
            },
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(onTap = acts.onOpen, onHold = { isMenuOpen = true }),
            padding = PaddingValues(start = Space.side, top = Space.hair, end = Space.hair, bottom = Space.hair),
            lead = {
                if (movement.isDone) {
                    Icon(painterResource(Design.drawable.check), contentDescription = null, tint = WindmillTheme.own.done)
                } else {
                    Icon(painterResource(equipmentSymbol(movement.movement.equipment)), contentDescription = null)
                }
            },
            trail = {
                Box(handle.size(48.dp), Alignment.Center) {
                    Icon(painterResource(Design.drawable.drag_handle), contentDescription = null)
                }
            },
        )
    }

    Box {
        if (acts.onRemove == null) row() else SwipedRow(place, onAway = acts.onRemove, comesBack = true) { row() }

        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, atEnd = true) {
            for (choice in choices) {
                MenuItem(
                    choice.words,
                    onClick = {
                        isMenuOpen = false
                        choice.act()
                    },
                    choice.symbol,
                    destroys = choice.destroys,
                )
            }
        }
    }
}
