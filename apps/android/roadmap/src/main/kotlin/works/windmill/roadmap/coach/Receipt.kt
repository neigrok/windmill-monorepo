package works.windmill.roadmap.coach

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.coach.AnswerPart
import works.windmill.design.R as Design
import works.windmill.design.theme.Space
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.coach.proposal.ProposalInShort
import works.windmill.roadmap.stepTitle

// A receipt is one line, and is read at a glance.
private const val MOST_WORDS = 8

private val Whitespace = Regex("\\s+")

// What stands under an answer about a roadmap.
sealed interface RoadmapPart : AnswerPart {
    // What Coach wrote itself, the first of the answer at 0.
    data class Wrote(val at: Int, val receipt: Receipt) : RoadmapPart {
        override val key get() = "receipt $at"
        override val isCard get() = false
    }

    data class Proposed(val proposal: ProposalInShort) : RoadmapPart {
        override val key get() = proposal.id
        override val isCard get() = true
    }
}

// One thing that Coach wrote, by the names that stood then. It leads to its step for as long as that `isThere`.
data class Receipt(
    val roadmap: String,
    val step: String,
    val name: String?,
    val change: Change,
    val isUndone: Boolean = false,
    val isThere: Boolean = true,
) {
    sealed interface Change {
        data object Completed : Change

        data object Reset : Change

        data object Renamed : Change

        data object Described : Change

        data object Relinked : Change

        // More of the step than one of these.
        data object Several : Change

        data class AddedSubtasks(val subtasks: List<String>) : Change

        data class Created(val follows: List<String?>) : Change

        data class Linked(val follows: String?) : Change

        // It filled the form of a new step for a person who had that open, and wrote nothing.
        data class Drafted(val rows: List<FormRow>) : Change
    }
}

enum class FormRow(@param:StringRes internal val words: Int) {
    Name(R.string.name),
    Description(R.string.description),
    Kind(R.string.kind),
    Requires(R.string.requires),
    Opens(R.string.opens),
    Links(R.string.links),
}

@Composable
internal fun Receipt.words(): String {
    if (isUndone) return stringResource(R.string.undone)

    val step = stepTitle(name)
    return when (change) {
        Receipt.Change.Completed -> cut(R.string.marked_done, step)
        Receipt.Change.Reset -> cut(R.string.marked_not_done, step)
        Receipt.Change.Renamed -> cut(R.string.step_renamed, step)
        Receipt.Change.Described -> cut(R.string.description_changed, step)
        Receipt.Change.Relinked -> cut(R.string.links_changed, step)
        Receipt.Change.Several -> cut(R.string.step_changed, step)
        is Receipt.Change.AddedSubtasks -> added(change.subtasks, step)
        is Receipt.Change.Created -> created(step, change.follows)
        is Receipt.Change.Linked -> cut(R.string.link_added, step, stepTitle(change.follows))
        is Receipt.Change.Drafted -> {
            val rows = change.rows.map { stringResource(it.words) }
            stringResource(R.string.draft_updated, rows.joinToString())
        }
    }
}

@Composable
private fun added(subtasks: List<String>, step: String): String {
    subtasks.singleOrNull()?.let { return cut(R.string.subtask_added, it) }

    val sentence = pluralStringResource(R.plurals.subtasks_added, subtasks.size)
    val count = number(subtasks.size)
    return cut(listOf(step)) { (name) -> sentence.format(count, name) }
}

@Composable
private fun created(step: String, follows: List<String?>): String {
    if (follows.isEmpty()) return cut(R.string.step_added, step)

    val first = stepTitle(follows.first())
    if (follows.size == 1) return cut(R.string.step_added_needs, step, first)

    val sentence = stringResource(R.string.step_added_needs_more)
    val more = number(follows.size - 1)
    return cut(listOf(step, first)) { (name, followed) -> sentence.format(name, followed, more) }
}

@Composable
private fun cut(@StringRes sentence: Int, vararg names: String): String {
    val whole = stringResource(sentence)

    return cut(names.toList()) { shown -> whole.format(*shown.toTypedArray()) }
}

// A sentence in so many words as fit on its line: the name that has the most left gives up its last one, of two alike the
// later. No name is cut to nothing.
internal fun cut(names: List<String>, sentence: (List<String>) -> String): String {
    val words = names.map { it.split(Whitespace) }
    val left = words.map { it.size }.toMutableList()

    while (true) {
        val shown = names.indices.map { at ->
            if (left[at] == words[at].size) names[at] else words[at].take(left[at]).joinToString(" ") + "…"
        }
        val said = sentence(shown)
        val longest = left.indices.maxWith(compareBy({ left[it] }, { it }))
        if (countOfWords(said) <= MOST_WORDS || left[longest] == 1) return said

        left[longest]--
    }
}

// What only divides or counts is none.
private fun countOfWords(sentence: String) = sentence.split(Whitespace).count { it != "·" && !it.startsWith("+") }

// Written of itself, so it asks for nothing and leads to its step.
@Composable
internal fun ReceiptLine(receipt: Receipt, onStep: (() -> Unit)?) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val symbol = if (receipt.isUndone) Design.drawable.replay else Design.drawable.check_circle
    val opening = if (onStep == null) Modifier.semantics(mergeDescendants = true) {} else Modifier.clickable(role = Role.Button, onClick = onStep)

    Row(
        Modifier.clip(MaterialTheme.shapes.small).then(opening).heightIn(min = 48.dp).padding(end = Space.close),
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(
            painterResource(symbol),
            contentDescription = null,
            Modifier.size(20.dp),
            if (receipt.isUndone) quiet else MaterialTheme.colorScheme.primary,
        )
        Text(
            receipt.words(),
            Modifier.weight(1f, fill = false),
            color = if (receipt.isUndone) quiet else MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodyMedium,
        )
        if (onStep != null) Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp), quiet)
    }
}
