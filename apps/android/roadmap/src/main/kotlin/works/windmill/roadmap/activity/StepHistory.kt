package works.windmill.roadmap.activity

import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import java.time.Clock
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.colour
import works.windmill.roadmap.dates
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.stepTitle

// When the step was added and when it was completed, the last first.
@Composable
fun StepHistory(step: String, roadmap: OpenRoadmap, clock: Clock, onBack: () -> Unit) {
    val dates = dates(clock)
    val days = activity(roadmap, step, dates.today)
    var page by retain { mutableStateOf<StepPage?>(null) }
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
        DayList(days.orEmpty(), inside) { day ->
            val moments = day.rows.flatten()
            itemsIndexed(moments) { at, moment ->
                ListRow(
                    RowWords(
                        stringResource(if (moment.isCompletion) R.string.completed else R.string.added),
                        meta = dates.within(day.name, moment.at),
                    ),
                    voice = RowVoice.Body,
                    place = RowPlace.at(at, moments.size),
                    lead = { MomentSymbol(moment.isCompletion, moment.hue.colour) },
                )
            }
        }
    }
}
