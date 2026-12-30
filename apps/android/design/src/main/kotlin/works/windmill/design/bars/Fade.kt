package works.windmill.design.bars

import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.tappableElement
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp

// What scrolls melts into the page as it nears a bar or a foot, at an edge that has more behind it. `covered` is how much
// of its top a bar lies over.
@Composable
fun Modifier.fade(
    scroll: ScrollableState,
    page: Color = MaterialTheme.colorScheme.surface,
    covered: Density.() -> Float = { 0f },
): Modifier = drawWithContent {
    drawContent()

    val band = Size(size.width, 24.dp.toPx())
    val clear = page.copy(alpha = 0f)

    if (scroll.canScrollBackward) {
        val top = covered()
        drawRect(Brush.verticalGradient(listOf(page, clear), startY = top, endY = top + band.height), Offset(0f, top), band)
    }
    if (scroll.canScrollForward) {
        val top = size.height - band.height
        drawRect(Brush.verticalGradient(listOf(clear, page), startY = top, endY = size.height), Offset(0f, top), band)
    }
}

// The page's own ground goes on under the phone's three buttons, and what scrolls there shows through it a little.
// A phone without them has nothing there to read.
@Composable
fun Modifier.underButtons(page: Color = MaterialTheme.colorScheme.surface): Modifier {
    val buttons = WindowInsets.tappableElement
    val ground = page.copy(alpha = 0.9f)

    return drawWithContent {
        drawContent()

        val left = buttons.getLeft(this, layoutDirection).toFloat()
        val right = buttons.getRight(this, layoutDirection).toFloat()
        val bottom = buttons.getBottom(this).toFloat()
        drawRect(ground, size = Size(left, size.height))
        drawRect(ground, Offset(size.width - right, 0f), Size(right, size.height))
        drawRect(ground, Offset(0f, size.height - bottom), Size(size.width, bottom))
    }
}
