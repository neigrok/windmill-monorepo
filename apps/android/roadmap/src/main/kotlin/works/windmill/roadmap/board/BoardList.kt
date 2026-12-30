package works.windmill.roadmap.board

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.design.words.Dates
import works.windmill.design.words.number
import works.windmill.roadmap.BoardGroup
import works.windmill.roadmap.R
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState

// What a list of steps is drawn for: to act on each of them, or to choose several.
class BoardUse(val acts: StepActs, val dates: Dates, val choice: Choice?, val onChoose: (Choice) -> Unit)

// The steps in their groups. Rows come in windows as they near the screen, however many there are.
@Composable
fun BoardList(
    drawn: DrawnBoard,
    layout: BoardLayout,
    use: BoardUse,
    onGroup: (BoardGroup) -> Unit,
    onShare: (() -> Unit)?,
    scroll: LazyListState,
    inside: PaddingValues,
) {
    val board = drawn.board

    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(inside).fade(scroll),
        state = scroll,
        contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side),
    ) {
        if (layout.isAllDone) item("all done", contentType = "all done") { AllDone(board.done.count, onShare, Modifier.animateItem()) }

        if (board.upNext.count > 0) {
            head(StepState.UpNext, board.upNext.count, HeadVoice.Strong)
            steps(StepState.UpNext, drawn.upNext, drawn.upNext.count, use) { it }
        }

        if (board.locked.count > 0) {
            head(StepState.Locked, board.locked.count, HeadVoice.Quiet)
            steps(StepState.Locked, drawn.locked, layout.lockedShown, use, layout::lockedPlace)
            if (layout.leadsToLocked) {
                item("show all", contentType = "door") {
                    GroupDoor(stringResource(R.string.show_all), underNames = true, onTap = { onGroup(BoardGroup.Locked) })
                }
            }
        }

        if (layout.showsDone) {
            head(StepState.Done, board.done.count, HeadVoice.Quiet)
            steps(StepState.Done, drawn.done, drawn.done.count, use) { it }
        }
        if (layout.leadsToDone) {
            item("done", contentType = "door") {
                GroupDoor(stringResource(R.string.steps_done), underNames = false, onTap = { onGroup(BoardGroup.Done) })
            }
        }
    }
}

// One group whole, on a page of its own.
@Composable
fun GroupList(
    state: StepState,
    rows: Windows<StepRow>,
    use: BoardUse,
    scroll: LazyListState,
    inside: PaddingValues,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize().padding(inside).fade(scroll),
        state = scroll,
        contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side),
    ) { steps(state, rows, rows.count, use) { it } }
}

private fun LazyListScope.head(state: StepState, count: Int, voice: HeadVoice) {
    item("head of $state", contentType = "head") {
        val title = when (state) {
            StepState.UpNext -> R.string.up_next
            StepState.Locked -> R.string.locked
            StepState.Done -> R.string.steps_done
        }

        SectionHead(stringResource(title), Modifier.animateItem(), voice, number(count))
    }
}

private fun LazyListScope.steps(state: StepState, rows: Windows<StepRow>, shown: Int, use: BoardUse, place: (Int) -> Int) {
    items(shown, key = { rows.row(place(it)).id }, contentType = { state }) { at ->
        val row = rows.row(place(at))

        Step(row, state, ground(state, at, shown) { rows.row(place(it)).id in use.acts.work.lit }, isLast = at == shown - 1, use)
    }
}

// Up next stands on cards. The others lie on the page, but for those that are lit, which make one card together.
private fun ground(state: StepState, at: Int, shown: Int, isLit: (Int) -> Boolean): RowPlace {
    if (state == StepState.UpNext) return RowPlace.at(at, shown)
    if (!isLit(at)) return RowPlace.Bare

    val follows = at > 0 && isLit(at - 1)
    val leads = at < shown - 1 && isLit(at + 1)
    return when {
        follows && leads -> RowPlace.Middle
        follows -> RowPlace.Bottom
        leads -> RowPlace.Top
        else -> RowPlace.Alone
    }
}

@Composable
private fun LazyItemScope.Step(row: StepRow, state: StepState, place: RowPlace, isLast: Boolean, use: BoardUse) {
    val gap = if (state == StepState.UpNext && !isLast) Modifier.padding(bottom = RowGap) else Modifier
    val modifier = Modifier.animateItem().then(gap)
    val choice = use.choice

    if (choice == null) {
        BoardRow(row, state, place, use.acts, use.dates, modifier)
        return
    }

    ChoiceRow(row, state, place, choice.holds(row.id), onToggle = { use.onChoose(choice.toggled(row.id)) }, use.dates, modifier)
}

// The way to steps that the Board does not show. It stands where the names do, or where the heads do.
@Composable
private fun LazyItemScope.GroupDoor(words: String, underNames: Boolean, onTap: () -> Unit) {
    ListRow(
        RowPlace.Bare,
        Modifier.animateItem(),
        RowVoice.Quiet,
        RowActs(onTap),
        padding = PaddingValues(start = if (underNames) 56.dp else Space.side, top = 18.dp, end = Space.side, bottom = 18.dp),
        trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp)) },
    ) { Text(words, style = MaterialTheme.typography.labelLarge) }
}

@Composable
private fun AllDone(count: Int, onShare: (() -> Unit)?, modifier: Modifier) {
    Column(
        modifier.fillMaxWidth().padding(horizontal = Space.side, vertical = Space.part),
        Arrangement.spacedBy(Space.line),
        Alignment.CenterHorizontally,
    ) {
        Icon(
            painterResource(Design.drawable.check_circle_filled),
            contentDescription = null,
            Modifier.size(40.dp),
            tint = MaterialTheme.colorScheme.primary,
        )

        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.hair)) {
            Text(
                counted(R.plurals.all_steps_done, count),
                Modifier.semantics { heading() },
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.titleLargeEmphasized,
            )
            Text(
                stringResource(R.string.add_a_step_when_ready),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        onShare?.let { Button(stringResource(R.string.share), it, style = ButtonStyle.Neutral) }
    }
}
