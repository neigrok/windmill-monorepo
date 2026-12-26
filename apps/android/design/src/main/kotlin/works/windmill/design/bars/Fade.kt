package works.windmill.design.bars

import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

// What scrolls melts into the page as it nears a bar or a foot, at an edge that has more behind it.
@Composable
fun Modifier.fade(
    scroll: ScrollableState,
    page: Color = MaterialTheme.colorScheme.surface,
): Modifier = drawWithContent {
    drawContent()

    val band = Size(size.width, 24.dp.toPx())
    val clear = page.copy(alpha = 0f)

    if (scroll.canScrollBackward) {
        drawRect(Brush.verticalGradient(listOf(page, clear), startY = 0f, endY = band.height), size = band)
    }
    if (scroll.canScrollForward) {
        val top = size.height - band.height
        drawRect(Brush.verticalGradient(listOf(clear, page), startY = top, endY = size.height), Offset(0f, top), band)
    }
}
