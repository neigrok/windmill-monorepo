package works.windmill.gym.routines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SwipedRow
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.gym.R

// Every routine there is. A tap opens one, a finger held on it opens its menu, and a swipe to the left asks whether to
// delete it. Rows that wait on the person stand `above`. Without `onStart` there is no workout to start. Where none has come yet, nothing is said.
@Composable
fun RoutineList(
    program: Program,
    onOpen: (Routine) -> Unit,
    onDelete: (Routine) -> Unit,
    modifier: Modifier = Modifier,
    onStart: ((Routine) -> Unit)? = null,
    above: List<@Composable () -> Unit> = emptyList(),
) {
    val routines = program.routines
    val scroll = rememberLazyListState()
    var held by rememberSaveable { mutableStateOf<String?>(null) }

    if (routines.isEmpty() && above.isEmpty() && program.isWhole) {
        Box(modifier.fillMaxSize(), Alignment.Center) {
            StatePage(Design.drawable.list_alt, stringResource(R.string.no_routines_yet))
        }
        return
    }

    LazyColumn(
        modifier = modifier.fillMaxSize().fade(scroll),
        state = scroll,
        contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
        verticalArrangement = Arrangement.spacedBy(RowGap),
    ) {
        items(above.size) { above[it]() }
        if (above.isNotEmpty()) item { Spacer(Modifier.height(Space.line)) }

        itemsIndexed(routines, key = { _, routine -> routine.id }) { at, routine ->
            val place = RowPlace.at(at, routines.size)

            Box(Modifier.animateItem()) {
                SwipedRow(place, onAway = { onDelete(routine) }, comesBack = true) {
                    ListRow(
                        RowWords(routine.name, routineLine(routine, program.lastTrained(routine.id))),
                        voice = RowVoice.Body,
                        place = place,
                        acts = RowActs(
                            onTap = { onOpen(routine) },
                            // With one act the menu is named after it, and with two TalkBack only says that there is one.
                            holdSays = if (onStart == null) stringResource(R.string.delete_routine) else null,
                            onHold = { held = routine.id },
                        ),
                    )
                }

                Menu(held == routine.id, onDismiss = { held = null }, atEnd = true) {
                    onStart?.let { start ->
                        MenuItem(
                            stringResource(R.string.start_workout),
                            onClick = {
                                held = null
                                start(routine)
                            },
                            symbol = Design.drawable.play_arrow,
                        )
                    }
                    MenuItem(
                        stringResource(R.string.delete_routine),
                        onClick = {
                            held = null
                            onDelete(routine)
                        },
                        symbol = Design.drawable.delete,
                        destroys = true,
                    )
                }
            }
        }
    }
}

// 5 movements · trained 3 days ago
@Composable
private fun routineLine(routine: Routine, lastTrained: LastTrained): String {
    val movements = counted(R.plurals.count_of_movements, routine.lines.size)

    return when (lastTrained) {
        LastTrained.NotKnown -> movements
        LastTrained.Never -> "$movements · ${stringResource(R.string.never_trained)}"
        is LastTrained.DaysAgo -> "$movements · ${stringResource(R.string.trained_when, daysAgo(lastTrained.days))}"
    }
}

@Composable
internal fun DeletionQuestion(work: ProgramWork) {
    val routine = work.asked ?: return

    Dialog(
        title = stringResource(R.string.delete_routine_question, routine.name),
        yes = Answer(stringResource(R.string.delete_routine), destroys = true, act = work::confirm),
        onNo = work::cancel,
        text = stringResource(R.string.past_workouts_stay, routine.name),
        no = stringResource(R.string.cancel_deletion),
    )
}
