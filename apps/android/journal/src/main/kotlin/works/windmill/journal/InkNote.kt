package works.windmill.journal

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

private val Caveat = FontFamily(Font(R.font.caveat_regular))

// The first run's one note, written by hand over the page with an arrow to the lit caret. It stands at the start of the
// words and takes no room. `caret` is the middle of the caret's line, from where the note is placed. On a screen too low
// for the whole of it under `bar`, it is left out, and then it is not `onShown`.
@Composable
fun InkNote(caret: Float, bar: Dp, onShown: () -> Unit, modifier: Modifier = Modifier) {
    val large = largeText
    val lamp = MaterialTheme.colorScheme.primary
    val arrow = if (large) 111.dp else 92.dp
    val drawn = remember { Animatable(0f) }
    val written = remember { Animatable(0f) }

    var isShown by remember { mutableStateOf(false) }
    LaunchedEffect(isShown) { if (isShown) onShown() }

    LaunchedEffect(Unit) {
        launch { drawn.animateTo(1f, tween(durationMillis = 320, delayMillis = 200)) }
        launch { written.animateTo(1f, tween(durationMillis = 160, delayMillis = 520)) }
    }

    Text(
        stringResource(if (large) R.string.just_start_typing_on_two_lines else R.string.just_start_typing),
        modifier = modifier
            .clearAndSetSemantics { }
            .layout { measurable, constraints ->
                val note = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0))
                val rise = note.height + (Space.close + arrow).toPx() - caret

                layout(0, 0) {
                    val top = coordinates?.positionInWindow()?.y ?: 0f
                    if (top - rise >= bar.toPx()) note.place(0, -rise.roundToInt())
                }
            }
            .onPlaced { isShown = true }
            .drawBehind {
                val line = Stroke(1.6.dp.toPx())
                for (stroke in arrowStrokes(arrow.toPx(), drawn.value)) drawPath(stroke, lamp, style = line)
            }
            .graphicsLayer {
                alpha = written.value
                // Caveat's letters lean out of their box, and a layer of its own would cut them there.
                compositingStrategy = CompositingStrategy.ModulateAlpha
            }
            .padding(end = 6.dp),
        color = lamp,
        style = handwriting(),
    )
}

// Caveat has no Bengali letter, and the system's own look as large when they are smaller.
@Composable
private fun handwriting(): TextStyle = when (LocalConfiguration.current.locales[0].language) {
    "bn" -> TextStyle(fontSize = 20.sp, lineHeight = 1.5.em)
    else -> TextStyle(fontFamily = Caveat, fontSize = 24.sp, lineHeight = 1.25.em)
}

// From under the first word round the page's margin to the caret, then the arrow's head, as far as they are drawn.
private fun DrawScope.arrowStrokes(height: Float, drawn: Float): List<Path> {
    val tip = Offset((-6).dp.toPx(), size.height + Space.close.toPx() + height)
    val curve = Path().apply {
        moveTo(14.dp.toPx(), tip.y - height)
        cubicTo((-24).dp.toPx(), tip.y - height * 0.7f, (-20).dp.toPx(), tip.y - height * 0.35f, tip.x, tip.y)
    }
    val head = Path().apply {
        moveTo(tip.x + 3.2.dp.toPx(), tip.y - 8.4.dp.toPx())
        lineTo(tip.x, tip.y)
        lineTo(tip.x - 6.2.dp.toPx(), tip.y - 6.5.dp.toPx())
    }

    return listOf(curve.upTo(drawn / 0.8f), head.upTo((drawn - 0.8f) / 0.2f))
}

private fun Path.upTo(share: Float): Path {
    val whole = PathMeasure().also { it.setPath(this, forceClosed = false) }

    return Path().also { whole.getSegment(0f, whole.length * share.coerceIn(0f, 1f), it) }
}
