package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import java.time.Clock
import java.time.Instant
import java.time.LocalDate
import works.windmill.design.R as Design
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
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.colour
import works.windmill.roadmap.day
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.stepTitle
import works.windmill.roadmap.time

private class Happened(val at: Instant, val words: Int, val symbol: Int)

// When the step was added and when it was done, the last first: at what time today, and on what day before.
@Composable
fun StepHistory(step: String, roadmap: OpenRoadmap, clock: Clock, onBack: () -> Unit) {
    val scroll = rememberLazyListState()
    var page by remember { mutableStateOf<StepPage?>(null) }
    LaunchedEffect(roadmap) { roadmap.page(step)?.let { page = it } }

    RoomPage(
        bar = {
            TopBar(
                stringResource(R.string.history),
                line = page?.let { stepTitle(it.step.row.title) },
                lead = { BackButton(onBack) },
            )
        },
    ) { inside ->
        val shown = page ?: return@RoomPage
        val today = LocalDate.now(clock)
        val (now, earlier) = listOfNotNull(
            shown.step.row.doneAt?.let { Happened(it, R.string.completed, Design.drawable.check_circle_filled) },
            shown.addedAt?.let { Happened(it, R.string.added, Design.drawable.add) },
        ).partition { it.at.atZone(clock.zone).toLocalDate() == today }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            for ((head, happened) in listOf(R.string.today to now, R.string.earlier to earlier)) {
                if (happened.isEmpty()) continue

                item { SectionHead(stringResource(head), voice = HeadVoice.Quiet) }
                itemsIndexed(happened) { at, each ->
                    ListRow(
                        RowWords(stringResource(each.words), meta = if (happened == now) time(each.at, clock) else day(each.at, clock)),
                        voice = RowVoice.Body,
                        place = RowPlace.at(at, happened.size),
                        lead = { Icon(painterResource(each.symbol), contentDescription = null, tint = shown.step.row.kind.hue.colour) },
                    )
                }
            }
        }
    }
}
