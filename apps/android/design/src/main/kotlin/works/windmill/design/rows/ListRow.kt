package works.windmill.design.rows

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CornerBasedShape
import androidx.compose.material3.ListItemColors
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ListItemShapes
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// Name for the thing itself, Body for a plain list or a setting, Quiet for what waits or is over.
enum class RowVoice { Name, Body, Quiet }

// Where a row stands among its neighbours, which gives it its corners. A Bare one has no ground.
enum class RowPlace {
    Top, Middle, Bottom, Alone, Bare;

    companion object {
        fun at(index: Int, count: Int): RowPlace = when {
            count == 1 -> Alone
            index == 0 -> Top
            index == count - 1 -> Bottom
            else -> Middle
        }
    }
}

// How far neighbours of one group stand apart.
val RowGap = 2.dp

// What a tap and a held finger do. TalkBack says `holdSays` for the second, since nothing on the row shows it.
class RowActs(val onTap: () -> Unit, val holdSays: String? = null, val onHold: (() -> Unit)? = null)

// The words of a row, and how it says them. A name is read whole. Only a long list, whose rows each open their page,
// shortens it.
class RowWords(val title: String, val second: String? = null, val meta: String? = null, val shortened: Boolean = false)

@Composable
fun ListRow(
    words: RowWords,
    modifier: Modifier = Modifier,
    voice: RowVoice = RowVoice.Name,
    place: RowPlace = RowPlace.Alone,
    acts: RowActs? = null,
    lead: (@Composable () -> Unit)? = null,
    trail: (@Composable () -> Unit)? = null,
) {
    val padding = PaddingValues(horizontal = Space.side, vertical = 14.dp)
    val stacked = largeText
    val leading: (@Composable () -> Unit)? =
        if (lead == null || stacked) null else ({ Box(Modifier.padding(end = Space.hair)) { Lead(lead) } })
    val trailing: (@Composable () -> Unit)? =
        if (stacked || (words.meta == null && trail == null)) null else ({ Trail(words.meta, trail) })
    val content = @Composable { if (stacked) StackedWords(words, voice, lead, trail) else Words(words, voice) }

    if (acts == null) {
        SegmentedListItem(
            shapes = place.shapes,
            modifier = modifier,
            leadingContent = leading,
            trailingContent = trailing,
            colors = place.colours(voice),
            contentPadding = padding,
            content = content,
        )
        return
    }

    SegmentedListItem(
        onClick = acts.onTap,
        onLongClick = acts.onHold,
        onLongClickLabel = acts.holdSays,
        shapes = place.shapes,
        modifier = modifier,
        leadingContent = leading,
        trailingContent = trailing,
        colors = place.colours(voice),
        contentPadding = padding,
        content = content,
    )
}

@Composable
private fun Words(words: RowWords, voice: RowVoice) {
    Column {
        Title(words, voice)
        words.second?.let { Second(it, words.shortened) }
    }
}

// The symbol stands beside the name, and everything else goes under it from the row's own edge, so that no line is
// squeezed between a symbol and a number.
@Composable
private fun StackedWords(
    words: RowWords,
    voice: RowVoice,
    lead: (@Composable () -> Unit)?,
    trail: (@Composable () -> Unit)?,
) {
    val firstLine = with(LocalDensity.current) { voice.type.lineHeight.toDp() }

    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.line)) {
            lead?.let { Box(Modifier.heightIn(min = firstLine), Alignment.Center) { Lead(it) } }
            Box(Modifier.weight(1f)) { Title(words, voice) }
            trail?.let {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) {
                    Box(Modifier.heightIn(min = firstLine), Alignment.Center) { it() }
                }
            }
        }

        words.second?.let { Second(it, shortened = false) }
        words.meta?.let { Second(it, shortened = false) }
    }
}

@Composable
private fun Title(words: RowWords, voice: RowVoice) {
    Text(
        words.title,
        overflow = TextOverflow.Ellipsis,
        maxLines = if (words.shortened && !largeText) 1 else Int.MAX_VALUE,
        style = voice.type,
    )
}

@Composable
private fun Second(words: String, shortened: Boolean) {
    Text(
        words,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        overflow = TextOverflow.Ellipsis,
        maxLines = if (shortened) 1 else Int.MAX_VALUE,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun Lead(symbol: @Composable () -> Unit) {
    Box(Modifier.width(24.dp), Alignment.Center) { symbol() }
}

@Composable
private fun Trail(meta: String?, trail: (@Composable () -> Unit)?) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(Space.side),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.padding(start = Space.hair),
    ) {
        meta?.let { Second(it, shortened = false) }
        trail?.invoke()
    }
}

private val RowVoice.type: TextStyle
    @Composable get() = when (this) {
        RowVoice.Name -> MaterialTheme.typography.titleMedium
        RowVoice.Body, RowVoice.Quiet -> MaterialTheme.typography.bodyLarge
    }

private val RowVoice.ink: Color
    @Composable get() = when (this) {
        RowVoice.Name, RowVoice.Body -> MaterialTheme.colorScheme.onSurface
        RowVoice.Quiet -> MaterialTheme.colorScheme.onSurfaceVariant
    }

// A press lights the row in the shape it has, where Material's own would change it.
private val RowPlace.shapes: ListItemShapes
    @Composable get() {
        val end = MaterialTheme.shapes.large
        val joint = MaterialTheme.shapes.small
        val shape: CornerBasedShape = when (this) {
            RowPlace.Top -> joint.copy(topStart = end.topStart, topEnd = end.topEnd)
            RowPlace.Middle -> joint
            RowPlace.Bottom -> joint.copy(bottomStart = end.bottomStart, bottomEnd = end.bottomEnd)
            RowPlace.Alone, RowPlace.Bare -> end
        }

        return ListItemDefaults.shapes(shape, shape, shape, shape, shape, shape)
    }

@Composable
private fun RowPlace.colours(voice: RowVoice): ListItemColors {
    val ground = when (this) {
        RowPlace.Top, RowPlace.Middle, RowPlace.Bottom, RowPlace.Alone -> MaterialTheme.colorScheme.surfaceContainerLow
        RowPlace.Bare -> Color.Transparent
    }

    return ListItemDefaults.segmentedColors(
        containerColor = ground,
        contentColor = voice.ink,
        leadingContentColor = voice.ink,
        trailingContentColor = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
