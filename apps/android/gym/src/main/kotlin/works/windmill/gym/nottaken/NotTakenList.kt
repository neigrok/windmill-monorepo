package works.windmill.gym.nottaken

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.log.logDates
import works.windmill.gym.log.onThisPhone
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.counted

// The head of the log while something waits there: one workout is its own row, and more of them are one row that leads to all.
@Composable
internal fun notTakenRows(place: NotTakenPlace): List<@Composable () -> Unit> {
    val workouts = place.notTaken.workouts
    if (workouts.isEmpty()) return emptyList()

    val head = @Composable { SectionHead(onThisPhone, voice = HeadVoice.Quiet) }
    val row = @Composable {
        when (val one = workouts.singleOrNull()) {
            null -> Door(
                RowWords(counted(R.plurals.count_of_workouts, workouts.size), counted(R.plurals.need_you, workouts.size)),
                RowPlace.Alone,
                place.pages::openList,
            )
            else -> NotTakenRow(one, place.today, RowPlace.Alone) { place.pages.openWorkout(one.id) }
        }
    }
    return listOf(head, row)
}

@Composable
internal fun NotTakenListPage(
    workouts: List<NotTakenWorkout>,
    today: LocalDate,
    onOpen: (NotTakenWorkout) -> Unit,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()

    PageColumn(bar = { TopBar(onThisPhone, lead = { BackButton(onBack) }) }, snackbar = snackbar) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side + inside.calculateBottomPadding()),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            item("head") { SectionHead(stringResource(R.string.needs_you), voice = HeadVoice.Quiet) }
            itemsIndexed(workouts, key = { _, workout -> workout.id }) { at, workout ->
                NotTakenRow(workout, today, RowPlace.at(at, workouts.size)) { onOpen(workout) }
            }
        }
    }
}

@Composable
private fun NotTakenRow(workout: NotTakenWorkout, today: LocalDate, place: RowPlace, onTap: () -> Unit) {
    Door(RowWords(workout.title(logDates(today), today), workout.reason()), place, onTap)
}

@Composable
private fun Door(words: RowWords, place: RowPlace, onTap: () -> Unit) {
    ListRow(
        words,
        place = place,
        acts = RowActs(onTap),
        trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null) },
    )
}
