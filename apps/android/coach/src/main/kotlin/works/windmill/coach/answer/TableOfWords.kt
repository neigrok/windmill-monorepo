package works.windmill.coach.answer

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space

// A cell with more words than fit here has a second line, unless its table leaves room. Larger text has more of it.
private val WidestAtFirst = 144.dp
private val BesideColumn = 12.dp

// As wide as their words ask for, up to a bound. What is left over goes first to those that the bound cuts short, and then
// to all alike. Where even the bounded ones do not fit, they are as wide as they are.
internal fun columnWidths(wanted: List<Int>, bound: Int, room: Int): List<Int> {
    val bounded = wanted.map { minOf(it, bound) }
    val left = room - bounded.sum()
    val cut = wanted.sum() - bounded.sum()

    return when {
        left <= 0 -> bounded
        left < cut -> wanted.zip(bounded) { asks, has -> has + ((asks - has).toLong() * left / cut).toInt() }
        else -> wanted.map { it + (left - cut) / wanted.size }
    }
}

// All its rows share the widths of its columns. A row that still arrives has no say in them until it is whole, so nothing
// moves under a word that comes. A table that is wider than its page is pushed sideways. TalkBack reads a row at a time,
// each value after the name of its column.
@Composable
internal fun TableOfWords(table: AnswerBlock.Table, links: AnswerLinks) {
    val headStyle = MaterialTheme.typography.labelLarge
    val style = MaterialTheme.typography.bodyMedium
    val columns = maxOf(table.head.size, table.rows.maxOfOrNull(List<AnswerText>::size) ?: 0)
    val settled = if (table.isLastOpen) table.rows.dropLast(1) else table.rows
    val wanted = wantedWidths(columns, table.head, settled, headStyle, style, links)
    val density = LocalDensity.current

    BoxWithConstraints(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        val between = BesideColumn * (columns - 1)
        val widths = with(density) {
            val room = maxWidth - Space.side * 2 - between
            columnWidths(wanted, (WidestAtFirst * fontScale).roundToPx(), room.roundToPx()).map { it.toDp() }
        }
        val whole = widths.fold(between, Dp::plus)

        Column(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.side).width(whole)) {
            RowOfTable(table.head, widths, headStyle, links, Modifier.semantics(mergeDescendants = true) { heading() }, isHead = true)
            for (row in table.rows) {
                val said = row.withIndex().joinToString { (at, cell) ->
                    listOfNotNull(table.head.getOrNull(at), cell).map(AnswerText::words).filter(String::isNotBlank).joinToString(": ")
                }

                HorizontalDivider()
                RowOfTable(row, widths, style, links, Modifier.semantics(mergeDescendants = true) { contentDescription = said })
            }
        }
    }
}

// The width of the longest cell of each column, on one line.
@Composable
private fun wantedWidths(
    columns: Int,
    head: List<AnswerText>,
    rows: List<List<AnswerText>>,
    headStyle: TextStyle,
    style: TextStyle,
    links: AnswerLinks,
): List<Int> {
    val measurer = rememberTextMeasurer(cacheSize = 0)

    return remember(measurer, columns, head, rows, headStyle, style, links) {
        fun width(cell: AnswerText?, style: TextStyle) =
            if (cell == null) 0 else measurer.measure(links.annotated(cell, style.color), style, softWrap = false).size.width

        List(columns) { at -> maxOf(width(head.getOrNull(at), headStyle), rows.maxOfOrNull { width(it.getOrNull(at), style) } ?: 0) }
    }
}

@Composable
private fun RowOfTable(
    cells: List<AnswerText>,
    widths: List<Dp>,
    style: TextStyle,
    links: AnswerLinks,
    modifier: Modifier,
    isHead: Boolean = false,
) {
    val ink = if (isHead) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface

    Row(modifier.padding(vertical = Space.line), Arrangement.spacedBy(BesideColumn)) {
        widths.forEachIndexed { at, width ->
            Box(Modifier.width(width)) {
                cells.getOrNull(at)?.let { Words(it, style, links, ink = ink) }
            }
        }
    }
}
