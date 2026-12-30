package works.windmill.design.bars

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.text.BreakIterator
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Space
import works.windmill.design.theme.fitting
import works.windmill.design.theme.largeText
import works.windmill.design.theme.onItsSide
import works.windmill.design.theme.widest

private enum class BarPart { Lead, Title, Acts }

private val Arrow = 20.dp

// Material's own bar has one height, and cuts words that outgrow it. This one has the same measures and grows.
// The name is what gives way when there is no room, never an action. In large text it stands between the others where it is
// whole there in at most two lines, though it may grow a little less, and else under them, as large as it is anywhere, in as
// many lines as `ownLines`. A phone on its side lacks height and not width, and there it always stands between them. A name
// that opens a list wears a small arrow, and a page that has none is known by what leads the bar.
@Composable
fun TopBar(
    title: String? = null,
    modifier: Modifier = Modifier,
    line: String? = null,
    onTitle: (() -> Unit)? = null,
    ownLines: Int = 2,
    lead: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val type = MaterialTheme.typography
    val isLarge = largeText
    val mayStandUnder = isLarge && !onItsSide
    val leastOfTitle = if (isLarge && title != null) leastWidth(title, type.titleLarge) else 0.dp
    val leastOfLine = if (isLarge && line != null) leastWidth(line, type.bodySmall) else 0.dp
    val least = maxOf(leastOfTitle + if (onTitle == null) 0.dp else Arrow, leastOfLine)

    SubcomposeLayout(
        modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .semantics { isTraversalGroup = true }
            .windowInsetsPadding(TopAppBarDefaults.windowInsets)
            .heightIn(min = 64.dp)
            .padding(Space.hair),
    ) { constraints ->
        val width = constraints.maxWidth
        val leading = subcompose(BarPart.Lead) { Box(Modifier.readAs(BarPart.Lead)) { lead?.invoke() } }
            .single().measure(Constraints(maxWidth = width))
        val acts = subcompose(BarPart.Acts) { Row(Modifier.readAs(BarPart.Acts), Arrangement.Start, Alignment.CenterVertically, actions) }
            .single().measure(Constraints(maxWidth = width - leading.width))

        val besideLead = leading.width + (if (lead == null) Space.line else Space.hair).roundToPx()
        val beside = width - besideLead - acts.width - Space.close.roundToPx()
        val isUnder = mayStandUnder && beside.toDp() < least

        val start = if (isUnder) Space.line.roundToPx() else besideLead
        val room = (if (isUnder) width - start - Space.close.roundToPx() else beside).coerceAtLeast(0)
        val form = when {
            isUnder -> TitleForm(ownLines, growsLess = false)
            isLarge -> TitleForm(lines = 2, growsLess = true)
            else -> TitleForm(lines = 1, growsLess = false)
        }
        val words = subcompose(BarPart.Title) { if (title != null) Title(title, line, onTitle, room.toDp(), form) }
            .singleOrNull()?.measure(Constraints.fixedWidth(room))

        val height = words?.height ?: 0
        val row = maxOf(constraints.minHeight, leading.height, acts.height, if (isUnder) 0 else height)
        val inRow = { taken: Int -> Alignment.CenterVertically.align(taken, row) }

        layout(width, if (isUnder) row + height else row) {
            leading.placeRelative(0, inRow(leading.height))
            words?.placeRelative(start, if (isUnder) row else inRow(height))
            acts.placeRelative(width - acts.width, inRow(acts.height))
        }
    }
}

// TalkBack reads the name before the acts, though it may stand under them.
private fun Modifier.readAs(part: BarPart) = semantics {
    isTraversalGroup = true
    traversalIndex = part.ordinal.toFloat()
}

// Whether it grows less until its two lines hold all of it, or only until they break no word.
private class TitleForm(val lines: Int, val growsLess: Boolean)

// What a text takes in at most two lines, of which the second begins between words.
@Composable
private fun widthInTwoLines(text: String, style: TextStyle): Dp {
    val words = text.split(' ')

    return (1..words.size).minOf { second ->
        val lines = listOf(words.take(second), words.drop(second))
        widest(lines.map { it.joinToString(" ") }, style)
    }
}

// The same where the text has no room to grow.
@Composable
private fun leastWidth(text: String, style: TextStyle): Dp =
    widthInTwoLines(text, style.fitting(room = 0.dp, taken = widest(listOf(text), style)))

@Composable
private fun Title(title: String, line: String?, onTitle: (() -> Unit)?, room: Dp, form: TitleForm) {
    Column(
        verticalArrangement = Arrangement.Center,
        modifier = Modifier
            .readAs(BarPart.Title)
            .then(if (onTitle == null) Modifier else Modifier.opening(onTitle))
            .semantics(mergeDescendants = true) { heading() },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            BarText(
                title,
                MaterialTheme.typography.titleLarge,
                MaterialTheme.colorScheme.onSurface,
                room = if (onTitle == null) room else room - Arrow,
                form,
                Modifier.weight(1f, fill = false),
            )
            if (onTitle != null) {
                Icon(
                    painterResource(R.drawable.keyboard_arrow_down),
                    contentDescription = null,
                    modifier = Modifier.size(Arrow),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (line != null) {
            BarText(line, MaterialTheme.typography.bodySmall, MaterialTheme.colorScheme.onSurfaceVariant, room, form)
        }
    }
}

// What has no room even at the smallest size is cut at the end of the last line. A word that is longer than a line is cut at
// the end of it, never broken onto one more.
@Composable
private fun BarText(text: String, style: TextStyle, color: Color, room: Dp, form: TitleForm, modifier: Modifier = Modifier) {
    val taken = if (form.growsLess) widthInTwoLines(text, style) else widest(text.split(' '), style)
    val smaller = style.fitting(room - Space.hair, taken)
    val fitting = smaller.copy(lineHeight = style.lineHeight * (smaller.fontSize.value / style.fontSize.value))

    val width = with(LocalDensity.current) { room.coerceAtLeast(0.dp).roundToPx() }
    val laidOut = rememberTextMeasurer().measure(text, fitting, maxLines = form.lines, constraints = Constraints(maxWidth = width))
    val breaks = BreakIterator.getLineInstance().apply { setText(text) }

    Text(
        text,
        modifier,
        color,
        overflow = TextOverflow.Ellipsis,
        maxLines = if (breaks.isBoundary(laidOut.getLineEnd(0))) form.lines else 1,
        style = fitting,
    )
}

@Composable
private fun Modifier.opening(onClick: () -> Unit): Modifier = this
    .clip(MaterialTheme.shapes.medium)
    .clickable(role = Role.Button, onClick = onClick)
    .heightIn(min = 48.dp)

// The ways out of a page that are not the system's: back to the page beneath, and closed without an answer.
@Composable
fun BackButton(onClick: () -> Unit) = IconButton(R.drawable.arrow_back, stringResource(R.string.back), onClick)

@Composable
fun CloseButton(onClick: () -> Unit) = IconButton(R.drawable.close, stringResource(R.string.close), onClick)
