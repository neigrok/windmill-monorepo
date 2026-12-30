package works.windmill.roadmap.activity

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.time.Clock
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.state.StatePage
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.dates
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.StepMoment
import works.windmill.roadmap.stepTitle

// Each step as it was added or completed, by the day, the latest first. The many that were added together share a row, which
// unfolds into theirs.
@Composable
internal fun RoadmapActivity(roadmap: OpenRoadmap, clock: Clock, onStep: (String) -> Unit, onBack: () -> Unit) {
    val dates = dates(clock)
    val days = activity(roadmap, step = null, dates.today)
    var unfolded by rememberSaveable { mutableStateOf(emptyList<String>()) }

    RoomPage(bar = { TopBar(stringResource(R.string.activity), lead = { BackButton(onBack) }) }) { inside ->
        if (days == null) return@RoomPage
        if (days.isEmpty()) {
            Middle(inside) {
                StatePage(
                    Design.drawable.history,
                    stringResource(R.string.no_activity_yet),
                    words = stringResource(R.string.steps_show_here),
                )
            }
            return@RoomPage
        }

        DayList(days, inside) { day ->
            val rows = day.rows.flatMap { moments ->
                if (moments.key in unfolded) listOf(moments) + moments.map(::listOf) else listOf(moments)
            }
            itemsIndexed(rows, key = { _, moments -> moments.key }) { at, moments ->
                val place = RowPlace.at(at, rows.size)
                val time = dates.within(day.name, moments.first().at)
                val moment = moments.singleOrNull()

                if (moment != null) {
                    MomentRow(moment, time, place, onTap = { onStep(moment.step) }, Modifier.animateItem())
                    return@itemsIndexed
                }

                val isUnfolded = moments.key in unfolded
                TogetherRow(
                    moments.size,
                    time,
                    place,
                    isUnfolded,
                    onFold = { unfolded = if (isUnfolded) unfolded - moments.key else unfolded + moments.key },
                    Modifier.animateItem(),
                )
            }
        }
    }
}

// Steps that were added together go by the one that was first, so that their row stays unfolded as one more comes to it.
private val List<StepMoment>.key: String
    get() = last().run {
        when {
            size > 1 -> "together $step"
            isCompletion -> "completed $step"
            else -> "added $step"
        }
    }

@Composable
private fun MomentRow(moment: StepMoment, time: String, place: RowPlace, onTap: () -> Unit, modifier: Modifier) {
    val says = stringResource(if (moment.isCompletion) R.string.completed else R.string.added)

    ListRow(
        RowWords(stepTitle(moment.title), meta = time),
        modifier,
        voice = RowVoice.Body,
        place = place,
        acts = RowActs(onTap),
        lead = { MomentSymbol(moment.isCompletion, moment.hue.colour, says) },
        trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp)) },
    )
}

@Composable
private fun TogetherRow(count: Int, time: String, place: RowPlace, isUnfolded: Boolean, onFold: () -> Unit, modifier: Modifier) {
    val turn by animateFloatAsState(if (isUnfolded) 180f else 0f, label = "the fold's arrow")

    ListRow(
        RowWords(counted(R.plurals.count_of_steps, count), meta = time),
        modifier,
        voice = RowVoice.Body,
        place = place,
        acts = RowActs(onFold, tapSays = stringResource(if (isUnfolded) R.string.fold_steps else R.string.show_all)),
        lead = { MomentSymbol(isCompletion = false, MaterialTheme.colorScheme.onSurfaceVariant, stringResource(R.string.added)) },
        trail = { Icon(painterResource(Design.drawable.keyboard_arrow_down), contentDescription = null, Modifier.size(20.dp).rotate(turn)) },
    )
}
