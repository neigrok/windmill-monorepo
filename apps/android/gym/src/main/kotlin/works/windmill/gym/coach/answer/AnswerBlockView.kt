package works.windmill.gym.coach.answer

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import works.windmill.design.theme.Space

private const val FADES_IN_MS = 200

private val FirstColumn = 144.dp
private val OtherColumn = 88.dp
private val BesideColumn = 12.dp

// Words that came while one looked on, from this sign of their block. They fade in once, however often they are drawn.
internal class Arrival(val from: Int) {
    var isDrawn = false
}

@Composable
internal fun AnswerBlockView(block: AnswerBlock, onLink: (String) -> Unit, modifier: Modifier = Modifier, arrival: Arrival? = null) {
    val type = MaterialTheme.typography

    Box(modifier.fillMaxWidth()) {
        when (block) {
            is AnswerBlock.Paragraph -> Words(block.text, type.bodyLarge, onLink, arrival = arrival)
            is AnswerBlock.Heading -> Words(
                block.text,
                if (block.level <= 2) type.titleLarge else type.titleMedium,
                onLink,
                Modifier.semantics { heading() },
                arrival,
            )
            is AnswerBlock.Item -> ItemOfList(block, onLink, arrival)
            is AnswerBlock.Quote -> Quoted(block, onLink, arrival)
            is AnswerBlock.Code -> CodeText(block)
            is AnswerBlock.Table -> TableOfWords(block, onLink)
            AnswerBlock.Divider -> HorizontalDivider(Modifier.padding(vertical = Space.hair))
        }
    }
}

@Composable
private fun ItemOfList(item: AnswerBlock.Item, onLink: (String) -> Unit, arrival: Arrival?) {
    Row(
        Modifier.padding(start = Space.close + Space.side * item.level).semantics(mergeDescendants = true) {},
        Arrangement.spacedBy(Space.close),
    ) {
        Text(item.marker, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
        Words(item.text, MaterialTheme.typography.bodyLarge, onLink, arrival = arrival)
    }
}

@Composable
private fun Quoted(quote: AnswerBlock.Quote, onLink: (String) -> Unit, arrival: Arrival?) {
    Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(Space.line)) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))
        Words(quote.text, MaterialTheme.typography.bodyLarge, onLink, arrival = arrival, ink = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun CodeText(code: AnswerBlock.Code) {
    Text(
        code.text,
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.large)
            .background(MaterialTheme.colorScheme.surfaceContainerLow)
            .horizontalScroll(rememberScrollState())
            .padding(Space.side),
        softWrap = false,
        style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
    )
}

// The first column takes what the others leave, and a table that is wider than its page is pushed sideways. TalkBack reads
// a row at a time, each value after the name of its column.
@Composable
private fun TableOfWords(table: AnswerBlock.Table, onLink: (String) -> Unit) {
    val scale = LocalDensity.current.fontScale
    val columns = maxOf(table.head.size, table.rows.maxOfOrNull(List<AnswerText>::size) ?: 0)
    val others = (OtherColumn * scale + BesideColumn) * (columns - 1)

    BoxWithConstraints(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        val first = maxOf(FirstColumn * scale, maxWidth - Space.side * 2 - others)

        Column(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.side).width(first + others)) {
            RowOfTable(table.head, columns, first, scale, onLink, Modifier.semantics(mergeDescendants = true) { heading() }, isHead = true)
            for (row in table.rows) {
                val said = row.withIndex().joinToString { (at, cell) ->
                    listOfNotNull(table.head.getOrNull(at), cell).map(AnswerText::words).filter(String::isNotBlank).joinToString(": ")
                }

                HorizontalDivider()
                RowOfTable(row, columns, first, scale, onLink, Modifier.semantics(mergeDescendants = true) { contentDescription = said })
            }
        }
    }
}

@Composable
private fun RowOfTable(
    cells: List<AnswerText>,
    columns: Int,
    first: Dp,
    scale: Float,
    onLink: (String) -> Unit,
    modifier: Modifier,
    isHead: Boolean = false,
) {
    val colours = MaterialTheme.colorScheme
    val type = MaterialTheme.typography

    Row(modifier.padding(vertical = Space.line), Arrangement.spacedBy(BesideColumn)) {
        for (at in 0 until columns) {
            Box(Modifier.width(if (at == 0) first else OtherColumn * scale)) {
                cells.getOrNull(at)?.let {
                    val ink = if (isHead) colours.onSurfaceVariant else colours.onSurface
                    Words(it, if (isHead) type.labelLarge else type.bodyMedium, onLink, ink = ink)
                }
            }
        }
    }
}

@Composable
private fun Words(
    text: AnswerText,
    style: TextStyle,
    onLink: (String) -> Unit,
    modifier: Modifier = Modifier,
    arrival: Arrival? = null,
    ink: Color = MaterialTheme.colorScheme.onSurface,
) {
    val accent = MaterialTheme.colorScheme.primary
    val shown = remember(text, accent) { text.annotated(accent, onLink) }
    val laidOut = remember { arrayOfNulls<TextLayoutResult>(1) }

    Text(
        shown,
        modifier.fadingIn(arrival) { laidOut[0] },
        color = ink,
        onTextLayout = { laidOut[0] = it },
        style = style,
    )
}

private fun AnswerText.annotated(accent: Color, onLink: (String) -> Unit): AnnotatedString {
    val built = AnnotatedString.Builder(words)

    for (mark in marks) {
        when (val style = mark.style) {
            MarkStyle.Strong -> built.addStyle(SpanStyle(fontWeight = FontWeight.Bold), mark.start, mark.end)
            MarkStyle.Emphasis -> built.addStyle(SpanStyle(fontStyle = FontStyle.Italic), mark.start, mark.end)
            MarkStyle.Struck -> built.addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), mark.start, mark.end)
            MarkStyle.Code -> built.addStyle(SpanStyle(fontFamily = FontFamily.Monospace), mark.start, mark.end)
            is MarkStyle.Link -> {
                val look = TextLinkStyles(SpanStyle(color = accent, textDecoration = TextDecoration.Underline))
                built.addLink(LinkAnnotation.Url(style.address, look) { onLink(style.address) }, mark.start, mark.end)
            }
        }
    }
    return built.toAnnotatedString()
}

private class FadingPart(val from: Int) {
    // How much of the page's own colour still lies over it.
    val cover = Animatable(1f)
}

// What has just arrived comes out of the page's own colour, and the text is not laid out anew for it.
@Composable
private fun Modifier.fadingIn(arrival: Arrival?, laidOut: () -> TextLayoutResult?): Modifier {
    val parts = remember { mutableStateListOf<FadingPart>() }
    val page = MaterialTheme.colorScheme.surface
    val scope = rememberCoroutineScope()

    val fresh = remember(arrival) {
        arrival?.takeUnless(Arrival::isDrawn)?.let {
            it.isDrawn = true
            FadingPart(it.from).also(parts::add)
        }
    }
    LaunchedEffect(fresh) {
        if (fresh != null) {
            scope.launch {
                fresh.cover.animateTo(0f, tween(FADES_IN_MS))
                parts -= fresh
            }
        }
    }

    return drawWithContent {
        drawContent()
        val layout = laidOut() ?: return@drawWithContent
        val length = layout.layoutInput.text.length

        parts.forEachIndexed { at, part ->
            val to = minOf(parts.getOrNull(at + 1)?.from ?: length, length)
            if (part.from < to) drawPath(layout.getPathForRange(part.from, to), page, alpha = part.cover.value)
        }
    }
}
