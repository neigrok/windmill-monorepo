package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.over.Handle
import works.windmill.design.over.SheetHead
import works.windmill.design.over.sheetShape
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.board.Windows
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.refusalWords

// Copied steps read back, each in the state it will stand in, before any of them is added. What was refused would be refused
// again, so it can only be closed.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PasteStepsSheet(plan: Plan, refusal: Refusal?, isBusy: Boolean, onAdd: () -> Unit, onClose: () -> Unit) {
    val steps = remember(plan) { Windows(plan.steps) }
    val counts = planCounts(plan)

    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetMaxWidth = ColumnWidth,
        shape = sheetShape,
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        contentColor = MaterialTheme.colorScheme.onSurface,
        scrimColor = MaterialTheme.colorScheme.scrim,
        dragHandle = { Handle() },
    ) {
        SheetHead(stringResource(R.string.paste_steps), onClose = onClose) {
            Button(
                stringResource(R.string.add_steps),
                onAdd,
                style = ButtonStyle.Text,
                size = ButtonSize.Small,
                state = if (refusal == null && !isBusy) ButtonState.Enabled else ButtonState.Disabled,
            )
        }

        LazyColumn(contentPadding = PaddingValues(horizontal = Space.close), modifier = Modifier.navigationBarsPadding()) {
            items(counts) { (title, count) -> ListRow(RowWords(title, meta = count), voice = RowVoice.Body, place = RowPlace.Bare) }
            refusal?.let { item("refusal") { RefusalLine(refusalWords(it), Modifier.padding(horizontal = Space.side)) } }
            items(steps.count) { PlannedStepRow(steps.row(it)) }
        }
    }
}
