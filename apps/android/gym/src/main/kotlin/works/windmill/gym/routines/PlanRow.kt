package works.windmill.gym.routines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Space
import works.windmill.gym.R

// A movement of a routine and what it aims at. No fact is ever cut: a long language takes a second line. `number` is its
// place where the routine is read, and `handle` what a finger drags it by where it is edited.
@Composable
internal fun PlanRow(
    line: PlanLine,
    movement: Movement?,
    numbers: Numbers,
    place: RowPlace,
    modifier: Modifier = Modifier,
    number: Int? = null,
    acts: RowActs? = null,
    handle: (@Composable () -> Unit)? = null,
) {
    val plan = planWords(line, movement, numbers)
    val name = movement?.name ?: stringResource(R.string.movement_unavailable)
    val equipment = movement?.let { stringResource(equipmentName(it.equipment, it.isPair)) }
    val spoken = listOfNotNull(if (number == null) name else "$number. $name", equipment, plan.spoken).joinToString(", ")

    ListRow(
        place = place,
        modifier = modifier,
        acts = acts,
        padding = PaddingValues(start = Space.side, top = 14.dp, end = if (handle == null) Space.side else Space.hair, bottom = 14.dp),
        trail = handle,
    ) {
        Row(Modifier.clearAndSetSemantics { contentDescription = spoken }) {
            number?.let {
                Text(
                    it.toString(),
                    modifier = Modifier.alignByBaseline().widthIn(min = 24.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }

            Column(Modifier.alignByBaseline().weight(1f), Arrangement.spacedBy(Space.hair)) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                    Text(name, Modifier.alignByBaseline(), style = MaterialTheme.typography.titleMedium)
                    equipment?.let { Quiet(it, Modifier.alignByBaseline()) }
                }

                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(Space.line),
                    verticalArrangement = Arrangement.spacedBy(Space.hair),
                ) {
                    for (fact in plan.facts) FactWords(fact)
                }
            }
        }
    }
}

@Composable
private fun FactWords(fact: Fact) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.hair), verticalAlignment = Alignment.CenterVertically) {
        fact.symbol?.let {
            Icon(
                painterResource(it),
                contentDescription = null,
                modifier = Modifier.size(16.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Quiet(fact.words)
    }
}

@Composable
private fun Quiet(words: String, modifier: Modifier = Modifier) {
    Text(
        words,
        modifier = modifier,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}
