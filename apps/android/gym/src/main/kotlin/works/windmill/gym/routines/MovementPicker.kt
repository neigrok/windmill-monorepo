package works.windmill.gym.routines

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.SearchField
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space
import works.windmill.gym.R

// Every movement, and those that go by the words typed. One that the routine has already is ticked and rests. Words that
// are nobody's name can be made one, where there is an `onNew`. Whoever has a program on paper is led to Coach, where that is
// offered.
@Composable
fun MovementPicker(
    program: Program,
    numbers: Numbers,
    isInRoutine: (Movement) -> Boolean,
    onPick: (Movement) -> Unit,
    onNew: ((name: String) -> Unit)?,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit = {},
    title: String = stringResource(R.string.add_movement),
    onBuildRoutine: (() -> Unit)? = null,
) {
    val typed = rememberTextFieldState()
    val words = typed.text.toString().trim()
    val foremost = if (words.isEmpty()) program.foremost else emptyList()
    val found = remember(program, words) {
        if (words.isEmpty()) program.movements - program.foremost.toSet() else program.search(words)
    }
    val isNobodysName = words.isNotEmpty() && found.none { it.isCalled(words) }
    val scroll = rememberLazyListState()

    LaunchedEffect(words) { scroll.scrollToItem(0) }

    PageColumn(
        bar = {
            Column {
                TopBar(title, lead = { BackButton(onBack) }) {
                    if (words.isEmpty() && onNew != null) {
                        IconButton(Design.drawable.add, stringResource(R.string.new_movement), onClick = { onNew("") })
                    }
                }
                SearchField(typed, stringResource(R.string.search_movements), Modifier.padding(Space.side, Space.close))
            }
        },
        snackbar = snackbar,
    ) { inside ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            state = scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            if (isNobodysName && onNew != null) {
                item("create") {
                    ActRow(
                        stringResource(R.string.create_movement, words),
                        Design.drawable.add,
                        RowPlace.Alone,
                        onTap = { onNew(words) },
                        modifier = Modifier.padding(bottom = Space.side),
                    )
                }
            }

            val choice = @Composable { movement: Movement, place: RowPlace ->
                // Beside one that has its last set, one without it is read as never lifted.
                val lastSet = when (program.logReach) {
                    LogReach.NotReadYet, LogReach.NotWhole -> null
                    LogReach.Whole -> program.lastSet(movement.id)
                }
                MovementChoice(movement, movement.formerNameHolding(words), lastSet, numbers, isInRoutine(movement), place) {
                    onPick(movement)
                }
            }
            when (program.logReach) {
                // The foremost come above the others and each with its last set, so all of them come at once.
                LogReach.NotReadYet -> Unit
                LogReach.NotWhole, LogReach.Whole -> {
                    movements(R.string.the_six, foremost, choice)
                    movements(if (words.isEmpty()) R.string.all_movements else R.string.matches, found, choice)
                }
            }

            if (found.isEmpty() && foremost.isEmpty() && program.isWhole) {
                item("none") { QuietLine(stringResource(R.string.no_movement_by_that_name)) }
            }

            if (onBuildRoutine != null) {
                item("written program") {
                    Column(Modifier.padding(top = Space.side), Arrangement.spacedBy(Space.close)) {
                        QuietLine(stringResource(R.string.have_a_written_program))
                        ActRow(stringResource(R.string.build_my_routine), Design.drawable.forum, RowPlace.Alone, onBuildRoutine)
                    }
                }
            }
        }
    }
}

// Movements under a head, or nothing at all.
private fun LazyListScope.movements(
    @StringRes head: Int,
    movements: List<Movement>,
    choice: @Composable (Movement, RowPlace) -> Unit,
) {
    if (movements.isEmpty()) return

    item(head) { SectionHead(stringResource(head), voice = HeadVoice.Quiet) }
    itemsIndexed(movements, key = { _, movement -> movement.id }) { at, movement ->
        choice(movement, RowPlace.at(at, movements.size))
    }
}

private fun String.holds(words: String) = contains(words, ignoreCase = true)

// The older name that the words were found in, where its own does not hold them.
private fun Movement.formerNameHolding(words: String): String? =
    if (words.isEmpty() || name.holds(words)) null else formerNames.find { it.holds(words) }

private fun Movement.isCalled(words: String) = (formerNames + name).any { it.equals(words, ignoreCase = true) }

@Composable
private fun MovementChoice(
    movement: Movement,
    formerName: String?,
    lastSet: LastSet?,
    numbers: Numbers,
    isInRoutine: Boolean,
    place: RowPlace,
    onPick: () -> Unit,
) {
    val equipment = stringResource(equipmentName(movement.equipment, movement.isPair))
    val second = listOfNotNull(
        equipment,
        formerName?.let { stringResource(R.string.used_to_be, it) },
        lastSet?.words(movement.equipment, numbers),
    ).joinToString(" · ")

    Box(Modifier.alpha(if (isInRoutine) RESTING else 1f)) {
        ListRow(
            RowWords(movement.name, second),
            voice = RowVoice.Body,
            place = place,
            acts = if (isInRoutine) null else RowActs(onPick),
            trail = if (isInRoutine) {
                { Icon(painterResource(Design.drawable.check), stringResource(R.string.already_added)) }
            } else {
                null
            },
        )
    }
}

// Words under a group of rows, on the page's own ground.
@Composable
internal fun QuietLine(words: String, modifier: Modifier = Modifier) {
    Text(
        words,
        modifier = modifier.padding(start = Space.side, top = Space.close, end = Space.side),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}
