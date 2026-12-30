package works.windmill.gym.log

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.takeOrElse
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.gym.R
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.spoken
import works.windmill.gym.workout.words

internal class FinishedWorkoutActs(
    val onRecord: (Movement) -> Unit,
    val onFix: (Movement, LoggedSet) -> Unit,
    val onDelete: (Movement, LoggedSet) -> Unit,
    val onShare: () -> Unit,
    val onDiscard: () -> Unit,
    val onBack: () -> Unit,
)

// A workout that is over: what it came to in three numbers, and each movement's sets beside its plan. A movement's name leads
// to its record, and a set is put right by a tap.
@Composable
internal fun FinishedWorkoutPage(
    finished: FinishedWorkout,
    today: LocalDate,
    numbers: Numbers,
    acts: FinishedWorkoutActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val workout = finished.workout
    val notes = listOfNotNull(
        stringResource(R.string.closed_after_four_hours).takeIf { finished.closedItself },
        notOnAccountYet.takeIf { workout.isUnsent },
        stringResource(R.string.no_sets_in_workout).takeIf { finished.movements.isEmpty() },
    )

    PageColumn(
        bar = {
            TopBar(
                workout.shownName,
                line = logDates(today).span(workout.startedAt, workout.finishedAt),
                lead = { BackButton(acts.onBack) },
            ) {
                IconButton(Design.drawable.share, stringResource(R.string.share_workout), acts.onShare)
                WorkoutMenu(acts.onDiscard)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            item("facts") { FactTiles(workout.minutes, workout.countOfSets, finished.volumeKg, numbers) }
            items(notes) { QuietLine(it) }

            for (movement in finished.movements) {
                item(movement.movement.id) { MovementHead(movement, numbers, acts.onRecord) }
                itemsIndexed(movement.sets, key = { _, set -> set.set.id }) { at, set ->
                    Box(Modifier.animateItem()) {
                        SetRow(set, at, movement.sets.size, numbers, SetRowActs(
                            onFix = { acts.onFix(movement.movement, set.set) },
                            onDelete = { acts.onDelete(movement.movement, set.set) },
                        ))
                    }
                }
            }
        }
    }
}

@Composable
private fun WorkoutMenu(onDiscard: () -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(Design.drawable.more_vert, stringResource(R.string.workout_more), onClick = { isOpen = true })
        Menu(isOpen, onDismiss = { isOpen = false }, atEnd = true) {
            MenuItem(
                stringResource(R.string.discard_workout),
                onClick = {
                    isOpen = false
                    onDiscard()
                },
                symbol = Design.drawable.delete,
                destroys = true,
            )
        }
    }
}

// Its words have their colour named: Material would guess it from the ground, which it shares with another role.
@Composable
private fun Card(shape: Shape, content: @Composable () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Surface(shape = shape, color = colours.surfaceContainerLow, contentColor = colours.onSurface, content = content)
}

// How long, how many and how much, side by side, or under one another in large text.
@Composable
internal fun FactTiles(minutes: Int?, countOfSets: Int, volumeKg: Double?, numbers: Numbers) {
    val facts = listOfNotNull(
        minutes?.let { R.string.duration to workoutLength(it) },
        R.string.sets to "$countOfSets",
        volumeKg?.let { R.string.volume to stringResource(R.string.kg_in_all, numbers.volume(it)) },
    )
    val padding = Modifier.fillMaxWidth().padding(horizontal = Space.side, vertical = 14.dp)

    Card(MaterialTheme.shapes.large) {
        if (largeText) {
            Column(padding, Arrangement.spacedBy(Space.line)) { for ((name, value) in facts) Fact(stringResource(name), value) }
            return@Card
        }

        Row(padding, Arrangement.SpaceBetween, Alignment.CenterVertically) {
            facts.forEachIndexed { at, (name, value) ->
                if (at > 0) VerticalDivider(Modifier.height(32.dp), color = MaterialTheme.colorScheme.outlineVariant)
                Fact(stringResource(name), value)
            }
        }
    }
}

@Composable
private fun Fact(name: String, value: String) {
    Column(Modifier.semantics(mergeDescendants = true) { contentDescription = "$name, $value" }) {
        Text(value, Modifier.clearAndSetSemantics { }, style = MaterialTheme.typography.titleLargeEmphasized)
        Text(
            name,
            Modifier.clearAndSetSemantics { },
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

@Composable
private fun MovementHead(finished: FinishedMovement, numbers: Numbers, onRecord: (Movement) -> Unit) {
    ListRow(
        RowWords(finished.movement.name, finished.planned.words(numbers)),
        voice = RowVoice.Name,
        place = RowPlace.Bare,
        acts = RowActs(onTap = { onRecord(finished.movement) }),
        trail = { Icon(painterResource(Design.drawable.show_chart), contentDescription = null, Modifier.size(20.dp)) },
    )
}

private class SetRowActs(val onFix: () -> Unit, val onDelete: () -> Unit)

// One line of the card that a movement's sets make together.
@Composable
private fun SetRow(finished: FinishedSet, at: Int, count: Int, numbers: Numbers, acts: SetRowActs) {
    val set = finished.set
    val offPlan = finished.offPlan?.words(numbers)
    val spoken = listOfNotNull(set.spoken(numbers), offPlan, set.note.ifEmpty { null }).joinToString(", ")
    var isHeld by rememberSaveable { mutableStateOf(false) }

    SwipedRow(RowPlace.at(at, count), onAway = acts.onDelete, comesBack = true) {
        SetCard(at, count) {
            SetLine(
                set,
                offPlan,
                numbers,
                Modifier
                    .combinedClickable(role = Role.Button, onLongClick = { isHeld = true }, onClick = acts.onFix)
                    .clearAndSetSemantics { contentDescription = spoken },
            )
        }
    }

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        MenuItem(
            stringResource(R.string.fix_set),
            onClick = {
                isHeld = false
                acts.onFix()
            },
            symbol = Design.drawable.edit,
        )
        MenuItem(
            stringResource(R.string.delete_set),
            onClick = {
                isHeld = false
                acts.onDelete()
            },
            symbol = Design.drawable.delete,
            destroys = true,
        )
    }
}

// The part of the card that one of so many sets has.
@Composable
internal fun SetCard(at: Int, count: Int, content: @Composable () -> Unit) {
    val round = MaterialTheme.shapes.large
    val square = CornerSize(0.dp)
    val shape = round.copy(
        topStart = if (at == 0) round.topStart else square,
        topEnd = if (at == 0) round.topEnd else square,
        bottomStart = if (at == count - 1) round.bottomStart else square,
        bottomEnd = if (at == count - 1) round.bottomEnd else square,
    )

    Card(shape) {
        if (at > 0) HorizontalDivider(Modifier.padding(horizontal = Space.side), color = MaterialTheme.colorScheme.outlineVariant)
        content()
    }
}

// What is told `beside` the lift goes under it in large text.
@Composable
internal fun SetLine(set: LoggedSet, beside: String?, numbers: Numbers, modifier: Modifier, ink: Color = Color.Unspecified) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodyMedium
    val isStacked = largeText

    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.side, vertical = Space.line),
        Arrangement.spacedBy(Space.side),
        Alignment.CenterVertically,
    ) {
        Text("${set.number}", Modifier.widthIn(min = 16.dp), color = quiet, style = small)
        Column(Modifier.weight(1f)) {
            Text(set.lift.words(numbers), style = MaterialTheme.typography.bodyLarge)
            if (isStacked && beside != null) Text(beside, color = ink.takeOrElse { quiet }, style = small)
            if (set.note.isNotEmpty()) Text(set.note, color = quiet, style = small)
        }
        if (!isStacked && beside != null) Text(beside, color = ink.takeOrElse { quiet }, style = small)
    }
}
