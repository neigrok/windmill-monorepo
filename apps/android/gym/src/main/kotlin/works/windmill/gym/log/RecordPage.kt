package works.windmill.gym.log

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.equipmentName
import works.windmill.gym.workout.words

internal class RecordActs(val onWindow: (ChartWindow) -> Unit, val onEdit: (() -> Unit)?, val onBack: () -> Unit)

// A movement as the log knows it. `isKnown` is false for one that the gym no longer has. `marked` is the workout that led here.
// Its best is told only where the log `isWhole`.
internal class RecordShown(
    val movement: Movement,
    val isKnown: Boolean,
    val isWhole: Boolean,
    val window: ChartWindow,
    val marked: String?,
)

// What a movement came to: its best estimate, how that went over time, and the sets that were best before.
@Composable
internal fun RecordPage(
    shown: RecordShown,
    record: MovementRecord,
    today: LocalDate,
    numbers: Numbers,
    acts: RecordActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val dates = logDates(today)
    val movement = shown.movement

    PageColumn(
        bar = {
            TopBar(
                movement.name,
                line = if (shown.isKnown) stringResource(equipmentName(movement.equipment, movement.isPair)) else null,
                lead = { BackButton(acts.onBack) },
            ) { acts.onEdit?.let { IconButton(Design.drawable.edit, stringResource(R.string.edit_movement), it) } }
        },
        snackbar = snackbar,
    ) { inside ->
        if (!shown.isWhole) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
                StatePage(
                    Design.drawable.sync,
                    stringResource(R.string.record_still_syncing),
                    words = stringResource(R.string.record_needs_a_connection),
                )
            }
            return@PageColumn
        }
        if (record.headline == null && record.strength == null) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
                StatePage(
                    Design.drawable.show_chart,
                    stringResource(R.string.nothing_logged_yet),
                    words = stringResource(R.string.first_set_lands_here),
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
            record.headline?.let { headline ->
                item("headline") {
                    val line = if (headline.isEstimated) R.string.estimated_best else R.string.heaviest
                    BigNumber(numbers.load(headline.kg), stringResource(line, dates.full(headline.day)))
                }
            }
            record.strength?.let { item("strength") { StrengthOverTime(it, shown, numbers, dates, today, acts.onWindow) } }

            if (record.rows.isNotEmpty()) item("records") { SectionHead(stringResource(R.string.records), voice = HeadVoice.Quiet) }
            itemsIndexed(record.rows) { at, row ->
                val day = dates.spokenDay(row.day, today)
                DatedRow(
                    row.lift.words(numbers),
                    if (row.isHeaviest) stringResource(R.string.heaviest, day) else day,
                    RowPlace.at(at, record.rows.size),
                )
            }
        }
    }
}

// What the page of a record opens on: one number, and the day it was reached.
@Composable
internal fun BigNumber(kg: String, line: String, modifier: Modifier = Modifier) {
    Column(
        modifier.padding(start = Space.side, end = Space.side, bottom = Space.side).semantics(mergeDescendants = true) { },
    ) {
        Text(
            stringResource(R.string.kg_in_all, kg),
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.headlineLarge,
        )
        Text(line, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun DatedRow(title: String, day: String, place: RowPlace) {
    ListRow(RowWords(title, meta = day), voice = RowVoice.Body, place = place)
}

@Composable
private fun StrengthOverTime(
    strength: Strength,
    shown: RecordShown,
    numbers: Numbers,
    dates: LogDates,
    today: LocalDate,
    onWindow: (ChartWindow) -> Unit,
) {
    val words = ChartWords(
        title = stringResource(R.string.estimated_strength_chart),
        readings = strength.estimates.map { it.estimate }.map {
            stringResource(R.string.estimated_kg_on, numbers.load(it.kg), dates.spokenDay(it.day, today), it.lift.unbroken(numbers))
        },
        earlier = stringResource(R.string.earlier_workout),
        later = stringResource(R.string.later_workout),
        recent = stringResource(R.string.last_twelve_weeks),
        holding = counted(R.plurals.count_of_workouts, strength.countOfWorkouts),
    )
    val chart = strength.chart

    if (chart != null) {
        DatedChart(
            chart,
            words,
            shown.window,
            onWindow,
            numbers,
            dates,
            best = strength.estimates.indexOfFirst { it.isBest }.takeIf { it >= 0 },
            marked = strength.estimates.indexOfFirst { it.workout == shown.marked }.takeIf { it >= 0 },
        ) { from, to -> stringResource(R.string.no_workout_between, from, to) }
        return
    }

    Column {
        strength.untoldBest?.let {
            val estimate = stringResource(R.string.estimated_max, numbers.load(it.kg))
            ChartLine(stringResource(R.string.best_in_twelve_weeks, estimate, it.lift.unbroken(numbers)), isQuiet = false)
        }
        if (strength.estimates.isEmpty()) ChartLine(stringResource(R.string.no_estimate_in_window))
        WindowRow(words, shown.window, onWindow)
    }
}

// What stands where there is too little for a chart.
@Composable
internal fun ChartLine(words: String, isQuiet: Boolean = true) {
    Text(
        words,
        Modifier.padding(horizontal = Space.side),
        color = if (isQuiet) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
        style = MaterialTheme.typography.bodyMedium,
    )
}
