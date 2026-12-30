package works.windmill.design.rows

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import works.windmill.design.theme.Space

// Strong heads what matters now, Quiet the rest.
enum class HeadVoice { Strong, Quiet }

// The head of a group of rows. Its action is a small text button.
@Composable
fun SectionHead(
    title: String,
    modifier: Modifier = Modifier,
    voice: HeadVoice = HeadVoice.Strong,
    count: String? = null,
    action: (@Composable () -> Unit)? = null,
) {
    val type = MaterialTheme.typography
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val ink = when (voice) {
        HeadVoice.Strong -> MaterialTheme.colorScheme.onSurface
        HeadVoice.Quiet -> quiet
    }
    val above = when (voice) {
        HeadVoice.Strong -> Space.close
        HeadVoice.Quiet -> Space.side
    }

    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(start = Space.side, top = above, end = Space.side, bottom = Space.close),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), Arrangement.spacedBy(Space.close)) {
            Text(
                title,
                modifier = Modifier.weight(1f, fill = false).semantics { heading() },
                color = ink,
                style = if (voice == HeadVoice.Strong) type.titleLargeEmphasized else type.labelLarge,
            )
            count?.let {
                Text(it, color = quiet, style = if (voice == HeadVoice.Strong) type.titleLarge else type.bodyMedium)
            }
        }

        action?.let { Box(Modifier.reachingOver()) { it() } }
    }
}

// The target of a finger is taller than the line it stands in, and reaches over it above and below without making it taller.
fun Modifier.reachingOver(): Modifier = layout { measurable, constraints ->
    val action = measurable.measure(constraints.copy(minHeight = 0))
    layout(action.width, 0) { action.placeRelative(0, -action.height / 2) }
}
