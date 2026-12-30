package works.windmill.gym.log

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import works.windmill.design.R as Design
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.theme.largeText
import works.windmill.design.theme.widest
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers

// What a chart is of, and what it says of each dot, in their order.
internal class ChartWords(
    val title: String,
    val readings: List<String>,
    val earlier: String,
    val later: String,

    // The shorter of its two windows, and how much is in the one that is chosen.
    val recent: String,
    val holding: String,
)

private val PlotHeight = 176.dp
private val PlotInset = 6.dp
private val NarrowestAxis = 34.dp

// So far apart dots can still be told from one another. A chart with more of them scrolls.
private val DotRoom = 12.dp

// How long a reading stands after the finger has gone.
private val Lingering = 1500.milliseconds

// Dots over time between three lines, and the row to choose its window. A finger held on it and drawn along reads the dot that
// is nearest, in the place of what the window holds. `marked` wears a ring from the start.
@Composable
internal fun DatedChart(
    chart: Chart,
    words: ChartWords,
    window: ChartWindow,
    onWindow: (ChartWindow) -> Unit,
    numbers: Numbers,
    dates: LogDates,
    best: Int? = null,
    marked: Int? = null,
    gap: @Composable (from: String, to: String) -> String,
) {
    var reading by remember(chart) { mutableStateOf<Int?>(null) }
    var isHeld by remember(chart) { mutableStateOf(false) }

    LaunchedEffect(isHeld) {
        if (isHeld) return@LaunchedEffect
        delay(Lingering)
        reading = null
    }

    // TalkBack goes from dot to dot, and begins at the newest.
    fun step(by: Int): Boolean {
        isHeld = true
        reading = ((reading ?: marked ?: chart.dots.lastIndex) + by).coerceIn(chart.dots.indices)
        return true
    }

    Column {
        Plot(
            chart,
            reading,
            best,
            marked,
            numbers,
            dates,
            onRead = { reading = it },
            onHeld = { isHeld = it },
            Modifier.semantics {
                contentDescription = words.title
                stateDescription = words.readings.getOrNull(reading ?: marked ?: chart.dots.lastIndex).orEmpty()
                customActions = listOf(
                    CustomAccessibilityAction(words.earlier) { step(-1) },
                    CustomAccessibilityAction(words.later) { step(1) },
                )
            },
        )

        for (between in chart.gaps) {
            Text(
                gap(dates.short(between.after), dates.short(between.before)),
                Modifier.padding(start = Space.side, top = Space.hair, end = Space.side),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        WindowRow(words, window, onWindow, reading?.let(words.readings::getOrNull), isBest = reading != null && reading == best)
    }
}

@Composable
private fun Plot(
    chart: Chart,
    reading: Int?,
    best: Int?,
    marked: Int?,
    numbers: Numbers,
    dates: LogDates,
    onRead: (Int) -> Unit,
    onHeld: (Boolean) -> Unit,
    modifier: Modifier,
) {
    val colours = MaterialTheme.colorScheme
    val record = WindmillTheme.own.record
    val style = MaterialTheme.typography.bodySmall.copy(color = colours.onSurfaceVariant)
    val ruler = rememberTextMeasurer()
    val lineHeight = with(LocalDensity.current) { style.lineHeight.toDp() }

    val lines = listOf(chart.highKg, chart.middleKg, chart.lowKg)
    val names = lines.map(numbers::load)
    val axis = maxOf(widest(names, style) + Space.close, NarrowestAxis)
    val months = chart.months.map { dates.shortMonth(it.firstDay) }

    fun DrawScope.height(kg: Double): Float {
        val inset = PlotInset.toPx()
        val share = (chart.highKg - kg) / (chart.highKg - chart.lowKg)
        return inset + share.toFloat() * (PlotHeight.toPx() - 2 * inset)
    }

    Row(modifier.fillMaxWidth()) {
        Canvas(Modifier.width(axis).height(PlotHeight)) {
            lines.forEachIndexed { at, kg ->
                val name = ruler.measure(names[at], style)
                drawText(name, topLeft = Offset(0f, (height(kg) - name.size.height / 2).coerceAtLeast(0f)))
            }
        }

        BoxWithConstraints(Modifier.weight(1f)) {
            val width = maxOf(maxWidth, DotRoom * chart.dots.size)
            val density = LocalDensity.current
            val shown = (reading ?: marked)?.let(chart.dots::get)

            // Each chart opens at its newest end, or where the marked dot is in sight.
            val start = with(density) { marked?.let { (width * chart.dots[it].place - maxWidth / 2).roundToPx() } ?: Int.MAX_VALUE }
            val scroll = key(chart) { rememberScrollState(start.coerceAtLeast(0)) }

            Canvas(
                Modifier
                    .horizontalScroll(scroll)
                    .width(width)
                    .height(PlotHeight + Space.hair + lineHeight)
                    .reading(chart, onRead, onHeld),
            ) {
                fun across(place: Float) = PlotInset.toPx() + place * (size.width - 2 * PlotInset.toPx())

                for (kg in lines) {
                    drawLine(colours.outlineVariant, Offset(0f, height(kg)), Offset(size.width, height(kg)), 1.dp.toPx())
                }
                reading?.let(chart.dots::get)?.let { dot ->
                    val x = across(dot.place)
                    drawLine(colours.outline, Offset(x, 0f), Offset(x, PlotHeight.toPx()), 1.dp.toPx())
                }
                chart.dots.forEachIndexed { at, dot ->
                    drawCircle(if (at == best) record else colours.primary, 4.dp.toPx(), Offset(across(dot.place), height(dot.kg)))
                }
                shown?.let { drawCircle(colours.onSurface, 9.dp.toPx(), Offset(across(it.place), height(it.kg)), style = Stroke(1.5.dp.toPx())) }

                // A month whose name would run into that of the one before has none.
                var free = 0f
                chart.months.forEachIndexed { at, month ->
                    val name = ruler.measure(months[at], style)
                    val left = across(month.place).coerceAtMost(size.width - name.size.width)
                    if (left < free) return@forEachIndexed

                    drawText(name, topLeft = Offset(left, PlotHeight.toPx() + Space.hair.toPx()))
                    free = left + name.size.width + Space.hair.toPx()
                }
            }
        }
    }
}

// Reads the nearest dot while a finger is held and drawn along, with a touch at each.
@Composable
private fun Modifier.reading(chart: Chart, onRead: (Int) -> Unit, onHeld: (Boolean) -> Unit): Modifier {
    val haptics = LocalHapticFeedback.current
    val read by rememberUpdatedState(onRead)
    val held by rememberUpdatedState(onHeld)

    return pointerInput(chart) {
        var last = -1
        fun readAt(x: Float) {
            val inset = PlotInset.toPx()
            val place = (x - inset) / (size.width - 2 * inset)
            val nearest = chart.dots.indices.minByOrNull { abs(chart.dots[it].place - place) } ?: return
            if (nearest == last) return

            last = nearest
            haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
            read(nearest)
        }

        detectDragGesturesAfterLongPress(
            onDragStart = {
                last = -1
                held(true)
                readAt(it.x)
            },
            onDragEnd = { held(false) },
            onDragCancel = { held(false) },
        ) { change, _ ->
            change.consume()
            readAt(change.position.x)
        }
    }
}

// The choice between the last weeks and everything, and what the chart says beside it.
@Composable
internal fun WindowRow(
    words: ChartWords,
    window: ChartWindow,
    onWindow: (ChartWindow) -> Unit,
    reading: String? = null,
    isBest: Boolean = false,
) {
    val ink = when {
        reading == null -> MaterialTheme.colorScheme.onSurfaceVariant
        isBest -> WindmillTheme.own.record
        else -> MaterialTheme.colorScheme.onSurface
    }
    val saying = @Composable { modifier: Modifier, align: TextAlign ->
        Text(reading ?: words.holding, modifier, ink, textAlign = align, style = MaterialTheme.typography.bodyMedium)
    }

    if (largeText) {
        Column {
            WindowChoice(words.recent, window, onWindow)
            saying(Modifier.padding(horizontal = Space.side), TextAlign.Start)
        }
        return
    }

    Row(verticalAlignment = Alignment.CenterVertically) {
        WindowChoice(words.recent, window, onWindow)
        saying(Modifier.weight(1f).padding(end = Space.side), TextAlign.End)
    }
}

@Composable
private fun WindowChoice(recent: String, window: ChartWindow, onWindow: (ChartWindow) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    val names = ChartWindow.entries.associateWith {
        when (it) {
            ChartWindow.Recent -> recent
            ChartWindow.All -> stringResource(R.string.all_there_is)
        }
    }
    val says = stringResource(R.string.chart_window)

    Box {
        Row(
            Modifier
                .clip(MaterialTheme.shapes.medium)
                .clickable(role = Role.DropdownList) { isOpen = true }
                .semantics {
                    contentDescription = says
                    stateDescription = names.getValue(window)
                }
                .heightIn(min = 48.dp)
                .padding(horizontal = Space.side),
            Arrangement.spacedBy(Space.hair),
            Alignment.CenterVertically,
        ) {
            val ink = MaterialTheme.colorScheme.primary
            Text(names.getValue(window), color = ink, style = MaterialTheme.typography.labelLarge)
            Icon(painterResource(Design.drawable.keyboard_arrow_down), contentDescription = null, Modifier.size(20.dp), ink)
        }

        Menu(isOpen, onDismiss = { isOpen = false }) {
            for ((choice, name) in names) {
                MenuChoice(
                    name,
                    chosen = choice == window,
                    onClick = {
                        isOpen = false
                        onWindow(choice)
                    },
                )
            }
        }
    }
}
