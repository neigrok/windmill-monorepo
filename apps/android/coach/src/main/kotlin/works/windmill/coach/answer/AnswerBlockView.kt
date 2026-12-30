package works.windmill.coach.answer

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import works.windmill.design.theme.Space

private const val FADES_IN_MS = 200

// Words that came while one looked on, from this sign of their block. They fade in once, however often they are drawn.
internal class Arrival(val from: Int) {
    var isDrawn = false
}

@Composable
internal fun AnswerBlockView(block: AnswerBlock, links: AnswerLinks, modifier: Modifier = Modifier, arrival: Arrival? = null) {
    val type = MaterialTheme.typography

    Box(modifier.fillMaxWidth()) {
        when (block) {
            is AnswerBlock.Paragraph -> Words(block.text, type.bodyLarge, links, arrival = arrival)
            is AnswerBlock.Heading -> Words(
                block.text,
                if (block.level <= 2) type.titleLarge else type.titleMedium,
                links,
                Modifier.semantics { heading() },
                arrival,
            )
            is AnswerBlock.Item -> ItemOfList(block, links, arrival)
            is AnswerBlock.Quote -> Quoted(block, links, arrival)
            is AnswerBlock.Code -> CodeText(block)
            is AnswerBlock.Table -> TableOfWords(block, links)
            AnswerBlock.Divider -> HorizontalDivider(Modifier.padding(vertical = Space.hair))
        }
    }
}

@Composable
private fun ItemOfList(item: AnswerBlock.Item, links: AnswerLinks, arrival: Arrival?) {
    Row(
        Modifier.padding(start = Space.close + Space.side * item.level).semantics(mergeDescendants = true) {},
        Arrangement.spacedBy(Space.close),
    ) {
        Text(item.marker, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
        Words(item.text, MaterialTheme.typography.bodyLarge, links, arrival = arrival)
    }
}

@Composable
private fun Quoted(quote: AnswerBlock.Quote, links: AnswerLinks, arrival: Arrival?) {
    Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(Space.line)) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))
        Words(quote.text, MaterialTheme.typography.bodyLarge, links, arrival = arrival, ink = MaterialTheme.colorScheme.onSurfaceVariant)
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

@Composable
internal fun Words(
    text: AnswerText,
    style: TextStyle,
    links: AnswerLinks,
    modifier: Modifier = Modifier,
    arrival: Arrival? = null,
    ink: Color = MaterialTheme.colorScheme.onSurface,
) {
    val accent = MaterialTheme.colorScheme.primary
    val shown = remember(text, accent, links) { links.annotated(text, accent) }
    val laidOut = remember { arrayOfNulls<TextLayoutResult>(1) }

    Text(
        shown,
        modifier.fadingIn(arrival) { laidOut[0] },
        color = ink,
        onTextLayout = { laidOut[0] = it },
        style = style,
    )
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
