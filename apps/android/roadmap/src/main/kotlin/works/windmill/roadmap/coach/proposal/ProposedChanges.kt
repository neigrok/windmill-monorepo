package works.windmill.roadmap.coach.proposal

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.roadmap.R
import works.windmill.roadmap.kept.Counts

// All that a proposal changes, one step or kind after another, and what each of them costs. A record says what has been done,
// and still has the words that were there before.
@Composable
internal fun ProposedChanges(proposal: Proposal, onCopy: (words: String) -> Unit) {
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
        verticalArrangement = Arrangement.spacedBy(Space.side),
    ) {
        items(proposal.changes) { change -> WholeChange(change, proposal.isRecord, proposal.after, onCopy) }
    }
}

@Composable
private fun WholeChange(details: ProposedDetails, isRecord: Boolean, after: Counts?, onCopy: (words: String) -> Unit) {
    val colours = MaterialTheme.colorScheme
    val facts = details.facts(isRecord)
    val passages = if (isRecord) details.passages() else emptyList()
    val price = if (isRecord) null else details.price(after)

    Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
        Surface(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.large, color = colours.surfaceContainerLow, contentColor = colours.onSurface) {
            Column(Modifier.padding(horizontal = Space.side)) {
                Head(details, isRecord)
                for (fact in facts) {
                    HorizontalDivider()
                    FactLine(fact)
                }

                for (passage in passages) {
                    HorizontalDivider()
                    PassageLine(passage, onCopy)
                }
                if (!isRecord) details.described?.let {
                    HorizontalDivider()
                    Description(it)
                }
            }
        }

        price?.let {
            Text(it, Modifier.padding(horizontal = Space.side), color = colours.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun Head(details: ProposedDetails, isRecord: Boolean) {
    val colours = MaterialTheme.colorScheme
    val change = details.change

    Row(
        Modifier.fillMaxWidth().padding(vertical = Space.line).semantics(mergeDescendants = true) { heading() },
        Arrangement.spacedBy(Space.line),
        Alignment.CenterVertically,
    ) {
        Icon(
            painterResource(change.headline.symbol),
            contentDescription = null,
            tint = if (details.isRemoved) colours.onSurfaceVariant else colours.primary,
        )
        Column(Modifier.weight(1f)) {
            Text(change.title(), style = MaterialTheme.typography.titleMedium)
            Text(change.headline.words(isRecord), color = colours.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

// What it is over against how it is to be, or one over the other where the letters are large.
@Composable
private fun FactLine(fact: Fact) {
    val line = Modifier.fillMaxWidth().padding(vertical = Space.line).semantics(mergeDescendants = true) {}
    val label = @Composable { modifier: Modifier -> Text(fact.label, modifier, style = MaterialTheme.typography.bodyLarge) }
    val value = @Composable { modifier: Modifier, align: TextAlign ->
        Text(
            fact.value.orEmpty(),
            modifier,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = align,
            style = MaterialTheme.typography.bodyLarge,
        )
    }

    when {
        fact.value == null -> label(line)
        largeText -> Column(line) {
            label(Modifier)
            value(Modifier, TextAlign.Start)
        }
        else -> Row(line, Arrangement.SpaceBetween) {
            label(Modifier.weight(1f, fill = false))
            value(Modifier.weight(2f, fill = false).padding(start = Space.side), TextAlign.End)
        }
    }
}

@Composable
private fun Description(described: Rewritten) {
    Column(Modifier.fillMaxWidth().padding(vertical = Space.line), Arrangement.spacedBy(Space.close)) {
        if (described.from.isNotBlank()) {
            Text(
                described.from,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textDecoration = TextDecoration.LineThrough,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
        Text(described.to, style = MaterialTheme.typography.bodyLarge)
    }
}

// Words that another text took the place of can be copied, for they stand nowhere else.
@Composable
private fun PassageLine(passage: Passage, onCopy: (words: String) -> Unit) {
    val colours = MaterialTheme.colorScheme

    Row(Modifier.fillMaxWidth().padding(vertical = Space.close), Arrangement.spacedBy(Space.close), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(passage.label, color = colours.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
            SelectionContainer {
                Text(
                    passage.text,
                    color = if (passage.isEarlier) colours.onSurfaceVariant else colours.onSurface,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
        }
        if (passage.isEarlier) IconButton(Design.drawable.content_copy, stringResource(R.string.copy_words), { onCopy(passage.text) })
    }
}
