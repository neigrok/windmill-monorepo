package works.windmill.design.acts

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

// The room a ring takes, how far it stands from the edge of it, and how thick it is drawn.
enum class ProgressSize(internal val room: Dp, internal val margin: Dp, internal val stroke: Dp) {
    // Alone on a page that loads.
    Page(room = 48.dp, margin = 0.dp, stroke = 4.dp),

    // In a large button, and at the head of a line.
    Line(room = 24.dp, margin = 2.dp, stroke = 2.5.dp),

    // In a small button.
    SmallLine(room = 20.dp, margin = 1.dp, stroke = 2.5.dp),

    // Before a line of quiet words.
    QuietLine(room = 16.dp, margin = 0.5.dp, stroke = 2.dp),
}

// Something is under way, and nobody knows for how long. With motion off the ring stands still, all but closed.
@Composable
fun Progress(
    size: ProgressSize,
    modifier: Modifier = Modifier,
    colour: Color = MaterialTheme.colorScheme.onSurfaceVariant,
) {
    CircularProgressIndicator(
        modifier = modifier
            .size(size.room)
            .padding(size.margin),
        color = colour,
        strokeWidth = size.stroke,
        trackColor = Color.Transparent,
    )
}
