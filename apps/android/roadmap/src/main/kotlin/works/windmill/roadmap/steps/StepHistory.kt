package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.ListRow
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

// When the step was added and when it was done, the last first and under its day.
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
        val days = listOfNotNull(
            shown.step.row.doneAt?.let { Happened(it, R.string.completed, Design.drawable.check_circle_filled) },
            shown.addedAt?.let { Happened(it, R.string.added, Design.drawable.add) },
        ).groupBy { it.at.atZone(clock.zone).toLocalDate() }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side),
        ) {
            for ((_, happened) in days) {
                item { SectionHead(day(happened.first().at, clock)) }
                items(happened) {
                    ListRow(
                        RowWords(stringResource(it.words), meta = time(it.at, clock)),
                        voice = RowVoice.Body,
                        place = RowPlace.Bare,
                        lead = { Icon(painterResource(it.symbol), contentDescription = null, tint = shown.step.row.kind.hue.colour) },
                    )
                }
            }
        }
    }
}
