package works.windmill.gym.routines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.gym.R

// A routine as it is read: its movements in their order. Start comes to its foot with the workout, step 11 of android.md §12.
// Without a routine it says that this one is gone.
@Composable
fun RoutinePage(
    routine: Routine?,
    program: Program,
    limits: Limits,
    onEdit: () -> Unit,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit = {},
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
    ) { inside ->
        if (routine == null) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
                StatePage(StateSymbol.Gone, stringResource(R.string.routine_gone), words = stringResource(R.string.in_the_log_still))
            }
            return@PageColumn
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            state = scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(routine.lines) { at, line ->
                PlanRow(line, program.movement(line.movement), numbers, RowPlace.at(at, routine.lines.size), number = at + 1)
            }
        }
    }
}
