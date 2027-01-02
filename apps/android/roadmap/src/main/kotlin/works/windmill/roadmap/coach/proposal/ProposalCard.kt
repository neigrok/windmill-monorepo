package works.windmill.roadmap.coach.proposal

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.counted

private val SymbolSide = 20.dp

// What a person can do from a proposal's card. It is never applied from there: that stands in the review, under all of its
// changes. While an answer is under way no other can be given.
internal class ProposalActs(val isBusy: Boolean, val onOpen: () -> Unit, val onReject: () -> Unit)

// What was proposed, where it was said. Decided, it stays as the record of what was asked for, and once it is applied the
// whole card opens what has become of it.
@Composable
internal fun ProposalCard(proposal: ProposalInShort, acts: ProposalActs) {
    val colours = MaterialTheme.colorScheme
    val standing = proposal.standing
    val opening = if (standing == ProposalStanding.Applied) Modifier.clickable(role = Role.Button, onClick = acts.onOpen) else Modifier

    Surface(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.large, color = colours.surfaceContainerLow, contentColor = colours.onSurface) {
        Column(opening.padding(start = Space.side, top = Space.side, end = Space.side, bottom = Space.line), Arrangement.spacedBy(Space.line)) {
            Text(
                counted(OfCoach.plurals.suggested_changes, proposal.count),
                Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
            )
            for (change in proposal.first) ChangeLine(change)
            if (proposal.count > proposal.first.size) {
                Text(
                    counted(R.plurals.and_others, proposal.count - proposal.first.size),
                    Modifier.padding(start = SymbolSide + Space.line),
                    color = colours.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }

            if (standing == ProposalStanding.Waiting) Answers(acts) else Decided(standing)
        }
    }
}

@Composable
private fun ChangeLine(change: ProposedChange) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.line)) {
        Icon(
            painterResource(change.headline.symbol),
            contentDescription = null,
            Modifier.padding(top = 2.dp).size(SymbolSide),
            MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(change.line(), Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
    }
}

@Composable
private fun Answers(acts: ProposalActs) {
    val state = if (acts.isBusy) ButtonState.Disabled else ButtonState.Enabled

    TwoAnswers(
        no = { Button(stringResource(OfCoach.string.reject), acts.onReject, size = ButtonSize.Small, state = state) },
        yes = { Button(stringResource(OfCoach.string.review), acts.onOpen, style = ButtonStyle.Filled, size = ButtonSize.Small, state = state) },
    )
}

@Composable
private fun Decided(standing: ProposalStanding) {
    val colours = MaterialTheme.colorScheme
    val quiet = colours.onSurfaceVariant
    val words = standing.words().orEmpty()

    if (standing != ProposalStanding.Applied) {
        Text(words, Modifier.padding(bottom = Space.hair), color = quiet, style = MaterialTheme.typography.bodyMedium)
        return
    }

    Row(Modifier.fillMaxWidth().padding(top = Space.close, bottom = Space.hair), Arrangement.spacedBy(Space.line)) {
        Icon(painterResource(Design.drawable.check_circle_filled), contentDescription = null, Modifier.size(SymbolSide), colours.primary)
        Text(words, Modifier.weight(1f), color = quiet, style = MaterialTheme.typography.bodyMedium)
        Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(SymbolSide), quiet)
    }
}
