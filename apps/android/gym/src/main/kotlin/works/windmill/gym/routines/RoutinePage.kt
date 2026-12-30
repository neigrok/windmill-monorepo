package works.windmill.gym.routines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.gym.R

// A routine as it is read: its movements in their order, and at its foot Start, where there is a workout to start. Without a
// routine it says that this one is gone.
@Composable
fun RoutinePage(
    routine: Routine?,
    program: Program,
    limits: Limits,
    onEdit: () -> Unit,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit = {},
    onStart: (() -> Unit)? = null,
    isStarting: Boolean = false,
) {
    val scroll = rememberLazyListState()
    val numbers = numbers(limits)

    PageColumn(
        bar = {
            TopBar(routine?.name ?: stringResource(R.string.routine), lead = { BackButton(onBack) }) {
                if (routine != null) IconButton(Design.drawable.edit, stringResource(R.string.edit), onEdit)
            }
        },
        snackbar = snackbar,
        foot = {
            if (routine != null && onStart != null) {
                Foot {
                    Button(
                        stringResource(R.string.start),
                        onStart,
                        Modifier.fillMaxWidth(),
                        ButtonStyle.Filled,
                        state = if (isStarting) ButtonState.Working else ButtonState.Enabled,
                    )
                }
            }
        },
    ) { inside ->
        if (routine == null) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
                if (program.isWhole) {
                    StatePage(StateSymbol.Gone, stringResource(R.string.routine_gone), words = stringResource(R.string.in_the_log_still))
                } else {
                    // It comes by itself. Who has no connection reads what it waits for.
                    val waits = listOf(R.string.routine_may_still_come, R.string.history_needs_a_connection).map { stringResource(it) }
                    StatePage(Design.drawable.sync, stringResource(R.string.routine_not_on_phone), words = waits.joinToString(" "))
                }
            }
            return@PageColumn
        }

        // The rows go under the system's bar, but not under a foot.
        val underFoot = inside.calculateBottomPadding()
        val above = if (onStart == null) 0.dp else underFoot

        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(top = inside.calculateTopPadding(), bottom = above).fade(scroll),
            state = scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + underFoot - above),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(routine.lines) { at, line ->
                PlanRow(line, program.movement(line.movement), numbers, RowPlace.at(at, routine.lines.size), number = at + 1)
            }
        }
    }
}
