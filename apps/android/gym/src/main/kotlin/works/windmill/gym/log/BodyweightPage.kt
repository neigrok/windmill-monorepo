package works.windmill.gym.log

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import java.time.LocalDate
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
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.routines.counted

internal class BodyweightActs(
    val onWindow: (ChartWindow) -> Unit,
    val onCorrect: (DayWeight) -> Unit,
    val onDelete: (DayWeight) -> Unit,
    val onBack: () -> Unit,
)

// What a person weighed last, how that went over time, and every weigh-in before it. A tap puts one right. Until the log
// `isWhole` it says so, and never that there is no weigh-in.
@Composable
internal fun BodyweightPage(
    bodyweight: Bodyweight,
    window: ChartWindow,
    today: LocalDate,
    isWhole: Boolean,
    numbers: Numbers,
    acts: BodyweightActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val dates = logDates(today)

    PageColumn(
        bar = { TopBar(stringResource(R.string.bodyweight), lead = { BackButton(acts.onBack) }) },
        snackbar = snackbar,
    ) { inside ->
        val latest = bodyweight.latest
        if (latest == null && !isWhole) {
            QuietLine(stringResource(R.string.history_needs_a_connection), Modifier.padding(inside))
            return@PageColumn
        }
        if (latest == null) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
                StatePage(
                    Design.drawable.monitor_weight,
                    stringResource(R.string.no_weigh_ins_yet),
                    words = stringResource(R.string.weigh_in_from_the_log),
                )
            }
            return@PageColumn
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.side, Space.side, Space.side + inside.calculateBottomPadding()),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            if (!isWhole) item("still syncing") { QuietLine(stringResource(R.string.history_needs_a_connection)) }
            item("latest") {
                BigNumber(
                    numbers.load(latest.kg),
                    dates.full(latest.day),
                    Modifier
                        .fillMaxWidth()
                        .clip(MaterialTheme.shapes.large)
                        .clickable(role = Role.Button) { acts.onCorrect(latest) },
                )
            }
            item("chart") { WeightOverTime(bodyweight.chart, window, isWhole, numbers, dates, today, acts.onWindow) }

            itemsIndexed(bodyweight.earlier, key = { _, weight -> "${weight.day}" }) { at, weight ->
                Box(Modifier.animateItem().padding(top = if (at == 0) Space.close else 0.dp)) {
                    WeightRow(weight, RowPlace.at(at, bodyweight.earlier.size), numbers, dates, acts)
                }
            }
        }
    }
}

@Composable
private fun WeightOverTime(
    chart: Chart?,
    window: ChartWindow,
    isWhole: Boolean,
    numbers: Numbers,
    dates: LogDates,
    today: LocalDate,
    onWindow: (ChartWindow) -> Unit,
) {
    val dots = chart?.dots.orEmpty()
    val words = ChartWords(
        title = stringResource(R.string.bodyweight_chart),
        readings = dots.map { stringResource(R.string.kg_on, numbers.load(it.kg), dates.spokenDay(it.day, today)) },
        earlier = stringResource(R.string.earlier_weigh_in),
        later = stringResource(R.string.later_weigh_in),
        recent = stringResource(R.string.last_ninety_days),
        holding = counted(R.plurals.count_of_weigh_ins, dots.size),
    )

    if (chart == null) {
        Column {
            if (isWhole) ChartLine(stringResource(R.string.no_weigh_in_lately))
            WindowRow(words, window, onWindow)
        }
        return
    }

    val told = if (isWhole) chart else chart.copy(gaps = emptyList())
    DatedChart(told, words, window, onWindow, numbers, dates) { from, to -> stringResource(R.string.no_weigh_in_between, from, to) }
}

@Composable
private fun WeightRow(weight: DayWeight, place: RowPlace, numbers: Numbers, dates: LogDates, acts: BodyweightActs) {
    var isHeld by rememberSaveable { mutableStateOf(false) }

    SwipedRow(place, onAway = { acts.onDelete(weight) }, comesBack = true) {
        ListRow(
            RowWords(weight.words(numbers), meta = dates.full(weight.day)),
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(
                onTap = { acts.onCorrect(weight) },
                holdSays = stringResource(R.string.delete_weigh_in),
                onHold = { isHeld = true },
            ),
        )
    }

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        MenuItem(
            stringResource(R.string.delete_weigh_in),
            onClick = {
                isHeld = false
                acts.onDelete(weight)
            },
            symbol = Design.drawable.delete,
            destroys = true,
        )
    }
}
