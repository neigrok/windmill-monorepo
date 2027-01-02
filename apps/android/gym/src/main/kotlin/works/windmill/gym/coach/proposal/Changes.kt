package works.windmill.gym.coach.proposal

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.sp
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.Change
import works.windmill.gym.coach.ChangeKind
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.Sides
import works.windmill.gym.routines.counted

// As high as a line of the values on either side of it, and it grows with them.
private val ARROW = 16.sp

// One change as it is drawn. A dimmed one can no longer happen.
internal class ShownChange(val kind: ChangeKind, val title: String, val values: List<ValueWords>)

// A removal has no changes of its own: what goes is the routine, with its movements.
@Composable
internal fun Proposal.shownChanges(reader: ProposalReader): List<ShownChange> {
    if (target is ProposalTarget.OfRoutine && target.isRemoval) {
        val movements = reader.program.routines.find { it.id == target.id }?.lines?.size
        val count = movements?.let { ValueWords(stringResource(R.string.movements), Sides.Same(it.toString())) }
        val lastDone = lastDoneAt?.let { ValueWords(stringResource(R.string.last_done), Sides.Gone(reader.dates.day(it))) }

        return listOf(ShownChange(ChangeKind.Removed, target.name(), listOfNotNull(count, lastDone)))
    }
    return changes.map { it.shown(reader) }
}

@Composable
private fun Change.shown(reader: ProposalReader): ShownChange {
    val moved = movement?.let(reader.program::movement)
    val title = if (movement == null) stringResource(kind.words()) else moved?.name ?: stringResource(R.string.movement_unavailable)

    return ShownChange(kind, title, values.map { it.words(moved, reader.numbers) })
}

// Each change under the one before it, with a line between them. Where they stand short of all there is, each opens the review.
@Composable
internal fun ChangeLines(changes: List<ShownChange>, isDimmed: Boolean, onReview: (() -> Unit)? = null) {
    changes.forEachIndexed { at, change ->
        if (at > 0) HorizontalDivider()
        ChangeLine(change, isDimmed, onReview)
    }
}

@Composable
private fun ChangeLine(change: ShownChange, isDimmed: Boolean, onReview: (() -> Unit)?) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val kind = stringResource(change.kind.words())
    val isGone = change.kind == ChangeKind.Removed
    val spoken = if (change.title == kind) kind else "$kind, ${change.title}"
    val opening = onReview?.let {
        Modifier.clickable(onClickLabel = stringResource(OfCoach.string.review), role = Role.Button, onClick = it)
    } ?: Modifier

    Row(opening.fillMaxWidth().padding(vertical = Space.line), Arrangement.spacedBy(Space.line)) {
        Icon(painterResource(change.kind.symbol()), contentDescription = null, tint = if (isDimmed) quiet else change.kind.ink())

        Column(verticalArrangement = Arrangement.spacedBy(Space.hair)) {
            Text(
                change.title,
                Modifier.semantics { contentDescription = spoken },
                color = if (isDimmed || isGone) quiet else MaterialTheme.colorScheme.onSurface,
                textDecoration = if (isGone) TextDecoration.LineThrough else null,
                style = MaterialTheme.typography.titleMedium,
            )
            change.values.forEach { ValueLine(it, isDimmed) }
        }
    }
}

// The label at the start and the value at the end, on one line for as long as all of it fits. Else what it becomes stands under what it was, and a value without room beside its label goes under that.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ValueLine(value: ValueWords, isDimmed: Boolean) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val strong = if (isDimmed) quiet else MaterialTheme.colorScheme.onSurface
    val spoken = value.spoken()

    FlowRow(
        Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = spoken },
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(value.label, Modifier.padding(end = Space.line), color = quiet, style = MaterialTheme.typography.bodyMedium)

        when (val sides = value.sides) {
            is Sides.Changed -> FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                Old(sides.from)
                Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                    Icon(
                        painterResource(Design.drawable.arrow_forward),
                        contentDescription = null,
                        Modifier.size(with(LocalDensity.current) { ARROW.toDp() }).alignBy { it.measuredHeight * 13 / 16 },
                        quiet,
                    )
                    New(sides.to, strong, Modifier.alignByBaseline())
                }
            }
            is Sides.Same -> Text(sides.value, color = quiet, style = MaterialTheme.typography.bodyMedium)
            is Sides.New -> New(sides.value, strong)
            is Sides.Gone -> Old(sides.value)
        }
    }
}

// Load, 60 kg to 62.5 kg.
@Composable
private fun ValueWords.spoken(): String = when (sides) {
    is Sides.Changed -> stringResource(R.string.spoken_change, label, sides.from, sides.to)
    is Sides.Same -> "$label, ${sides.value}"
    is Sides.New -> "$label, ${sides.value}"
    is Sides.Gone -> "$label, ${sides.value}"
}

@Composable
private fun Old(words: String) {
    Text(
        words,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textDecoration = TextDecoration.LineThrough,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun New(words: String, ink: Color, modifier: Modifier = Modifier) {
    Text(words, modifier, color = ink, fontWeight = FontWeight.Medium, style = MaterialTheme.typography.bodyMedium)
}

@Composable
internal fun unchangedWords(count: Int): String = counted(R.plurals.no_change_in, count)
