package works.windmill.design.rows

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.takeOrElse
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space
import works.windmill.design.theme.fitting
import works.windmill.design.theme.largeText
import works.windmill.design.theme.widest

// Name for the thing itself, Past for one that is over and stands there a moment longer, Body for a plain list or a setting,
// Quiet for what waits or is over.
enum class RowVoice { Name, Past, Body, Quiet }

// Where a row stands among its neighbours, which gives it its corners. A Bare one has no ground, and a Lifted one is held
// by a finger over the others.
enum class RowPlace {
    Top, Middle, Bottom, Alone, Bare, Lifted;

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

// The least height of a row with a line under its name. One without it has Material's own 56 dp.
val TwoLineRow = 72.dp

// The ground of a row that is chosen among the others.
@Composable
fun chosenGround(isChosen: Boolean): Color = if (isChosen) MaterialTheme.colorScheme.primaryContainer else Color.Unspecified

// What a tap and a held finger do. TalkBack says `holdSays` for the second, since nothing on the row shows it, and
// `tapSays` for a tap that does something else than open what the row names.
class RowActs(
    val onTap: () -> Unit,
    val holdSays: String? = null,
    val onHold: (() -> Unit)? = null,
    val tapSays: String? = null,
)

// The words of a row, and how it says them. A name is read whole. Only a long list, whose rows each open their page,
// shortens it. `marked` is the part of the second line that a search has found.
class RowWords(
    val title: String,
    val second: String? = null,
    val meta: String? = null,
    val shortened: Boolean = false,
    // Whether the second line stands whole under a title that is cut, as numbers have to.
    val secondWhole: Boolean = false,
    val marked: IntRange? = null,
)

// A `metaSymbol` stands close before the row's meta.
@Composable
fun ListRow(
    words: RowWords,
    modifier: Modifier = Modifier,
    voice: RowVoice = RowVoice.Name,
    place: RowPlace = RowPlace.Alone,
    acts: RowActs? = null,
    padding: PaddingValues = place.padding(),
    ground: Color = Color.Unspecified,
    lead: (@Composable () -> Unit)? = null,
    metaSymbol: (@Composable () -> Unit)? = null,
    trail: (@Composable () -> Unit)? = null,
) {
    val stacked = largeText
    val leading: (@Composable () -> Unit)? =
        if (lead == null || stacked) null else ({ Box(Modifier.padding(end = Space.hair)) { Lead(lead) } })
    val trailing: (@Composable () -> Unit)? =
        if (stacked || (words.meta == null && trail == null)) null else ({ Trail(words.meta, metaSymbol, trail) })

    val sized = if (words.second == null) modifier else modifier.heightIn(min = TwoLineRow)

    ListRow(place, sized, voice, acts, padding, ground, lead = leading, trail = trailing) {
        if (stacked) StackedWords(words, voice, lead, metaSymbol, trail) else Words(words, voice)
    }
}

// A row whose words the page sets itself. A `ground` of its own lights it among the others.
@Composable
fun ListRow(
    place: RowPlace,
    modifier: Modifier = Modifier,
    voice: RowVoice = RowVoice.Name,
    acts: RowActs? = null,
    padding: PaddingValues = place.padding(),
    ground: Color = Color.Unspecified,
    lead: (@Composable () -> Unit)? = null,
    trail: (@Composable () -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    // By day the raised ground is as white as the others, and only its shadow tells it from them.
    val lifted = if (place == RowPlace.Lifted) modifier.shadow(6.dp, place.shape) else modifier

    if (acts == null) {
        SegmentedListItem(
            shapes = place.shapes,
            modifier = lifted,
            leadingContent = lead,
            trailingContent = trail,
            colors = place.colours(voice, ground),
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
        modifier = acts.tapSays?.let { lifted.semantics { onClick(it, action = null) } } ?: lifted,
        leadingContent = lead,
        trailingContent = trail,
        colors = place.colours(voice, ground),
        contentPadding = padding,
        content = content,
    )
}

@Composable
private fun Words(words: RowWords, voice: RowVoice) {
    Column {
        Title(words, voice.type)
        words.second?.let { Second(it, words.shortened && !words.secondWhole, words.marked) }
    }
}

// The symbol stands beside all of the words, so that a line under the name is seen to speak of it. A line has the width of
// the row but for that symbol, with no number beside it.
@Composable
private fun StackedWords(
    words: RowWords,
    voice: RowVoice,
    lead: (@Composable () -> Unit)?,
    metaSymbol: (@Composable () -> Unit)?,
    trail: (@Composable () -> Unit)?,
) {
    val firstLine = with(LocalDensity.current) { voice.type.lineHeight.toDp() }

    Row(horizontalArrangement = Arrangement.spacedBy(Space.line)) {
        lead?.let { Box(Modifier.heightIn(min = firstLine), Alignment.Center) { Lead(it) } }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.line)) {
                BoxWithConstraints(Modifier.weight(1f)) {
                    val longestWord = widest(words.title.split(' '), voice.type)

                    Title(words, voice.type.fitting(maxWidth - Space.hair, longestWord))
                }
                trail?.let {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) {
                        Box(Modifier.heightIn(min = firstLine), Alignment.Center) { it() }
                    }
                }
            }

            words.second?.let { Second(it, shortened = false, words.marked) }
            words.meta?.let { Meta(it, metaSymbol) }
        }
    }
}

@Composable
private fun Title(words: RowWords, style: TextStyle) {
    Text(
        words.title,
        overflow = TextOverflow.Ellipsis,
        maxLines = if (words.shortened && !largeText) 1 else Int.MAX_VALUE,
        style = style,
    )
}

@Composable
private fun Second(words: String, shortened: Boolean, marked: IntRange? = null) {
    val spans = marked?.let {
        val bold = SpanStyle(color = MaterialTheme.colorScheme.onSurface, fontWeight = FontWeight.Bold)
        listOf(AnnotatedString.Range(bold, it.first, it.last + 1))
    }

    Text(
        AnnotatedString(words, spans.orEmpty()),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        overflow = TextOverflow.Ellipsis,
        maxLines = if (shortened) 1 else Int.MAX_VALUE,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun Lead(symbol: @Composable () -> Unit) {
    Box(Modifier.widthIn(min = 24.dp), Alignment.Center) { symbol() }
}

@Composable
private fun Trail(meta: String?, metaSymbol: (@Composable () -> Unit)?, trail: (@Composable () -> Unit)?) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(Space.side),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.padding(start = Space.hair),
    ) {
        meta?.let { Meta(it, metaSymbol) }
        trail?.invoke()
    }
}

@Composable
private fun Meta(words: String, symbol: (@Composable () -> Unit)?) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) { symbol?.invoke() }
        Second(words, shortened = false)
    }
}

// What is left around a row's words. Above and below it is the least, and large text asks for more, on a card for most.
@Composable
fun RowPlace.padding(start: Dp = Space.side): PaddingValues {
    val above = if (!largeText) Space.close else if (this == RowPlace.Bare) 10.dp else 14.dp
    return PaddingValues(start = start, top = above, end = Space.side, bottom = above)
}

private val RowVoice.type: TextStyle
    @Composable get() = when (this) {
        RowVoice.Name, RowVoice.Past -> MaterialTheme.typography.titleMedium
        RowVoice.Body, RowVoice.Quiet -> MaterialTheme.typography.bodyLarge
    }

private val RowVoice.ink: Color
    @Composable get() = when (this) {
        RowVoice.Name, RowVoice.Body -> MaterialTheme.colorScheme.onSurface
        RowVoice.Past, RowVoice.Quiet -> MaterialTheme.colorScheme.onSurfaceVariant
    }

internal val RowPlace.shape: CornerBasedShape
    @Composable get() {
        val end = MaterialTheme.shapes.large
        val joint = MaterialTheme.shapes.small

        return when (this) {
            RowPlace.Top -> joint.copy(topStart = end.topStart, topEnd = end.topEnd)
            RowPlace.Middle -> joint
            RowPlace.Bottom -> joint.copy(bottomStart = end.bottomStart, bottomEnd = end.bottomEnd)
            RowPlace.Alone, RowPlace.Bare, RowPlace.Lifted -> end
        }
    }

// A press lights the row in the shape it has, where Material's own would change it.
private val RowPlace.shapes: ListItemShapes
    @Composable get() = shape.let { ListItemDefaults.shapes(it, it, it, it, it, it) }

@Composable
private fun RowPlace.colours(voice: RowVoice, own: Color): ListItemColors {
    val ground = when (this) {
        RowPlace.Top, RowPlace.Middle, RowPlace.Bottom, RowPlace.Alone -> MaterialTheme.colorScheme.surfaceContainerLow
        RowPlace.Bare -> Color.Transparent
        RowPlace.Lifted -> MaterialTheme.colorScheme.surfaceContainerHigh
    }

    return ListItemDefaults.segmentedColors(
        containerColor = own.takeOrElse { ground },
        contentColor = voice.ink,
        leadingContentColor = voice.ink,
        trailingContentColor = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
