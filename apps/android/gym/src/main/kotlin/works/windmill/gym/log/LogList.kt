package works.windmill.gym.log

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.rows.SwipedRow
import works.windmill.design.rows.TwoLineRow
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.theme.isTablet
import works.windmill.design.theme.largeText
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.routines.counted

// So many rows before the last one the older ones are asked for, so that nobody waits for them.
private const val AHEAD = 12

// The button over the list's end hides none of its last rows.
private val UnderButton = 88.dp

internal class LogActs(
    val onWorkout: (PastWorkout) -> Unit,
    val onBest: (LogRow.Best) -> Unit,
    val onWeight: (DayWeight) -> Unit,
    val onBodyweight: () -> Unit,
    val onShare: (PastWorkout) -> Unit,
    val onDiscard: (PastWorkout) -> Unit,
    val onDelete: (DayWeight) -> Unit,
    val onOlder: () -> Unit,
)

// What stands in the list, from its top down. The days' cards lie between quiet lines, and a head stands over the first card
// of its day.
internal sealed interface LogItem {
    val key: String

    data class Head(val day: LocalDate) : LogItem {
        override val key get() = "$day"
    }

    data class Month(val firstDay: LocalDate) : LogItem {
        override val key get() = "month $firstDay"
    }

    data class Card(val row: LogRow, val place: RowPlace, override val key: String) : LogItem

    data class End(val countOfWorkouts: Int) : LogItem {
        override val key get() = "end"
    }
}

internal val LogPage.items: List<LogItem>
    get() = days.flatMap(LogDay::items) + listOfNotNull(countOfWorkouts?.let(LogItem::End))

private val LogDay.items: List<LogItem>
    get() {
        val items = mutableListOf<LogItem>()
        val group = mutableListOf<Pair<LogRow, String>>()
        var hasHead = false

        fun closeGroup() {
            if (group.isEmpty()) return

            if (!hasHead) items += LogItem.Head(day)
            hasHead = true
            group.mapIndexedTo(items) { at, (row, key) -> LogItem.Card(row, RowPlace.at(at, group.size), key) }
            group.clear()
        }

        for (row in rows) {
            when (row) {
                is LogRow.Trained -> group += row to "workout ${row.workout.id}"
                is LogRow.Best -> group += row to "best ${row.movement.id} ${row.workout}"
                is LogRow.Weighed -> group += row to "weight ${row.weight.day}"
                is LogRow.FullMonth -> {
                    closeGroup()
                    items += LogItem.Month(row.firstDay)
                }
            }
        }
        closeGroup()

        return items
    }

// Every workout and weigh-in by its day, with the bests and full months in between. A tap opens one, a finger held on it
// opens its menu, and a swipe to the left asks whether it may go. Rows that wait on the person stand `above`.
@Composable
internal fun LogList(
    page: LogPage,
    today: LocalDate,
    isWhole: Boolean,
    isTraining: Boolean,
    scroll: LazyListState,
    numbers: Numbers,
    acts: LogActs,
    above: List<@Composable () -> Unit> = emptyList(),
) {
    val items = remember(page) { page.items }
    val dates = logDates(today)

    if (items.isEmpty() && above.isEmpty() && isWhole) {
        Box(Modifier.fillMaxSize(), Alignment.Center) {
            val title = if (isTraining) R.string.no_finished_workouts_yet else R.string.no_workouts_yet
            StatePage(Design.drawable.calendar_month, stringResource(title))
        }
        return
    }

    val isNearEnd by remember(scroll) {
        derivedStateOf { scroll.layoutInfo.run { (visibleItemsInfo.lastOrNull()?.index ?: 0) >= totalItemsCount - AHEAD } }
    }
    LaunchedEffect(isNearEnd, page) { if (isNearEnd && page.hasOlder) acts.onOlder() }

    // A list holds on to the row it stands at, so what comes over the first one would stay out of sight.
    DisposableEffect(above.isEmpty()) {
        if (scroll.firstVisibleItemIndex == 0 && scroll.firstVisibleItemScrollOffset == 0) scroll.requestScrollToItem(0)
        onDispose {}
    }

    LazyColumn(
        Modifier.fillMaxSize().fade(scroll),
        scroll,
        contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = UnderButton),
        verticalArrangement = Arrangement.spacedBy(RowGap),
    ) {
        items(above.size, key = { "above $it" }) { above[it]() }
        itemsIndexed(items, key = { _, item -> item.key }, contentType = { _, item -> item::class }) { _, item ->
            Box(Modifier.animateItem()) {
                when (item) {
                    is LogItem.Head -> SectionHead(dates.full(item.day), voice = HeadVoice.Quiet)
                    is LogItem.Month -> QuietLine(
                        stringResource(R.string.trained_every_week, dates.month(item.firstDay)),
                        Modifier.padding(top = Space.close),
                    )
                    is LogItem.End -> QuietLine(counted(R.plurals.count_of_workouts, item.countOfWorkouts), Modifier.padding(top = Space.close))
                    is LogItem.Card -> when (val row = item.row) {
                        is LogRow.Trained -> TrainedRow(row, item.place, dates, acts)
                        is LogRow.Best -> BestRow(row, item.place, numbers, acts)
                        is LogRow.Weighed -> WeighedRow(row.weight, item.place, dates, numbers, acts)
                        // It stands on no card.
                        is LogRow.FullMonth -> Unit
                    }
                }
            }
        }
    }
}

@Composable
private fun TrainedRow(row: LogRow.Trained, place: RowPlace, dates: LogDates, acts: LogActs) {
    val workout = row.workout
    var isHeld by rememberSaveable { mutableStateOf(false) }
    val facts = "${counted(R.plurals.count_of_sets, workout.countOfSets)} · ${workoutLength(workout.minutes)}"

    SwipedRow(place, onAway = { acts.onDiscard(workout) }, comesBack = true) {
        ListRow(
            RowWords(workout.shownName, facts, meta = dates.time(workout.startedAt), shortened = true, secondWhole = true),
            voice = RowVoice.Name,
            place = place,
            acts = RowActs(onTap = { acts.onWorkout(workout) }, onHold = { isHeld = true }),
            lead = { Icon(painterResource(Design.drawable.exercise), contentDescription = null) },
            metaSymbol = if (workout.isUnsent) ({ OnThisPhone() }) else null,
            trail = if (row.isBest) ({ Medal(stringResource(R.string.new_best)) }) else null,
        )
    }

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        MenuItem(
            stringResource(R.string.open_workout),
            onClick = {
                isHeld = false
                acts.onWorkout(workout)
            },
            symbol = Design.drawable.exercise,
        )
        MenuItem(
            stringResource(R.string.share_workout),
            onClick = {
                isHeld = false
                acts.onShare(workout)
            },
            symbol = Design.drawable.share,
        )
        MenuItem(
            stringResource(R.string.discard_workout),
            onClick = {
                isHeld = false
                acts.onDiscard(workout)
            },
            symbol = Design.drawable.delete,
            destroys = true,
        )
    }
}

@Composable
private fun OnThisPhone() {
    val symbol = if (isTablet) Design.drawable.tablet_android else Design.drawable.smartphone
    Icon(painterResource(symbol), onThisPhone, Modifier.size(16.dp))
}

internal val PastWorkout.shownName: String
    @Composable get() = name ?: stringResource(R.string.free_workout)

@Composable
private fun Medal(says: String?) {
    Icon(painterResource(Design.drawable.workspace_premium), says, Modifier.size(20.dp), WindmillTheme.own.record)
}

@Composable
private fun BestSymbol() {
    val symbol = painterResource(Design.drawable.workspace_premium)
    Icon(symbol, contentDescription = null, Modifier.padding(end = Space.hair), WindmillTheme.own.record)
}

@Composable
private fun BestRow(row: LogRow.Best, place: RowPlace, numbers: Numbers, acts: LogActs) {
    ListRow(
        place,
        Modifier.heightIn(min = TwoLineRow),
        acts = RowActs(onTap = { acts.onBest(row) }),
        lead = if (largeText) null else ({ BestSymbol() }),
    ) {
        Column {
            Text(
                stringResource(R.string.new_best_in, row.movement.name),
                color = WindmillTheme.own.record,
                style = MaterialTheme.typography.bodyLarge,
            )
            Text(
                stringResource(R.string.estimated_kg, numbers.load(row.kg)),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
private fun WeighedRow(weight: DayWeight, place: RowPlace, dates: LogDates, numbers: Numbers, acts: LogActs) {
    var isHeld by rememberSaveable { mutableStateOf(false) }

    SwipedRow(place, onAway = { acts.onDelete(weight) }, comesBack = true) {
        ListRow(
            RowWords(weight.words(numbers), stringResource(R.string.weigh_in_row), meta = weight.at?.let(dates::time)),
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(onTap = { acts.onWeight(weight) }, onHold = { isHeld = true }),
            lead = { Icon(painterResource(Design.drawable.monitor_weight), contentDescription = null) },
        )
    }

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        MenuItem(
            stringResource(R.string.bodyweight),
            onClick = {
                isHeld = false
                acts.onBodyweight()
            },
            symbol = Design.drawable.show_chart,
        )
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
