package works.windmill.roadmap.activity

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.design.words.Dates
import works.windmill.roadmap.R
import works.windmill.roadmap.kept.ActivityDay
import works.windmill.roadmap.kept.DayName
import works.windmill.roadmap.kept.OpenRoadmap

// What happened in the roadmap, or to one step of it. It is read again after each change, and once another day has come. None
// until it is read.
@Composable
internal fun activity(roadmap: OpenRoadmap, step: String?, today: LocalDate): List<ActivityDay>? {
    var days by retain(roadmap.id, step) { mutableStateOf<List<ActivityDay>?>(null) }
    LaunchedEffect(roadmap, today) { roadmap.activity(step)?.let { days = it } }

    return days
}

// The days one below another, each with its rows under its head.
@Composable
internal fun DayList(days: List<ActivityDay>, inside: PaddingValues, rows: LazyListScope.(ActivityDay) -> Unit) {
    val scroll = rememberLazyListState()

    LazyColumn(
        Modifier.fillMaxSize().padding(inside).fade(scroll),
        scroll,
        contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.side),
        verticalArrangement = Arrangement.spacedBy(RowGap),
    ) {
        for (day in days) {
            item(day.name, contentType = "day") { SectionHead(dayTitle(day.name), Modifier.animateItem(), HeadVoice.Quiet) }
            rows(day)
        }
    }
}

@Composable
private fun dayTitle(day: DayName): String = when (day) {
    DayName.Today -> stringResource(Design.string.today)
    DayName.Yesterday -> stringResource(Design.string.yesterday)
    DayName.Earlier -> stringResource(R.string.earlier)
}

// At what time it was on a day that the head names, and on what day before.
internal fun Dates.within(day: DayName, at: Instant): String = when (day) {
    DayName.Today, DayName.Yesterday -> time(at)
    DayName.Earlier -> short(day(at))
}

@Composable
internal fun MomentSymbol(isCompletion: Boolean, colour: Color, says: String? = null) {
    val symbol = if (isCompletion) Design.drawable.check_circle_filled else Design.drawable.add_circle_filled

    Icon(painterResource(symbol), says, tint = colour)
}
