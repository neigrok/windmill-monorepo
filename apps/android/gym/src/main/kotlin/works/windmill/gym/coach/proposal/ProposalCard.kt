package works.windmill.gym.coach.proposal

import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.Verdict
import works.windmill.gym.log.notOnAccountYet
import works.windmill.gym.routines.counted

// So many changes are shown before one asks for the rest.
private const val AT_FIRST = 2

// What was proposed, where it was said, and answered there. Its changes open all of them on a page. Decided, it stays as the
// record of what changed.
@Composable
internal fun ProposalCard(
    proposal: Proposal,
    reader: ProposalReader,
    isWorkoutOpen: Boolean,
    acts: ProposalActs,
    onReview: (Proposal) -> Unit,
) {
    when (val standing = proposal.standing) {
        ProposalStanding.Waiting -> Card {
            val subject = proposal.subject(isWorkoutOpen)

            Head(subject, proposal.target.name(), proposal.suggested(isWorkoutOpen))
            ShortChanges(proposal, reader, isDimmed = false, onReview = { onReview(proposal) })
            proposal.notApplied?.let { NotAppliedLine(proposal.words(it)) }

            ProposalAnswers(
                proposal,
                acts,
                yes = if (proposal.isRemoval) R.string.remove_routine else OfCoach.string.apply,
                style = when {
                    proposal.isRemoval -> ButtonStyle.Danger
                    subject == Subject.Later -> ButtonStyle.Neutral
                    else -> ButtonStyle.Filled
                },
                ButtonSize.Small,
                Modifier.padding(bottom = Space.line),
            )
        }
        is ProposalStanding.Outdated -> Card {
            val title = "${proposal.target.name()} · ${stringResource(OfCoach.string.out_of_date)}"

            val reason = proposal.notApplied?.let { proposal.words(it) } ?: proposal.reason(standing.by, reader.program)

            Head(Subject.Outdated, title, reason, isDimmed = true)
            ShortChanges(proposal, reader, isDimmed = true)
        }
        is ProposalStanding.Decided -> when (standing.verdict) {
            Verdict.Apply -> Card {
                val count = proposal.countOfChanges?.let { counted(OfCoach.plurals.count_of_changes, it) }
                val waits = notOnAccountYet.takeIf { proposal.isUnanswered }

                Head(Subject.Applied, proposal.applied(), listOfNotNull(count, waits).joinToString("\n").ifEmpty { null })
                ShortChanges(proposal, reader, isDimmed = false)
            }
            Verdict.Dismiss -> QuietProposalLine(proposal.rejected())
        }
    }
}

// What a head is about, by its symbol.
internal enum class Subject(@param:DrawableRes val symbol: Int) {
    Now(Design.drawable.list_alt),
    Later(Design.drawable.list_alt),
    Applied(Design.drawable.check_circle_filled),
    Outdated(Design.drawable.history),
}

private val Subject.ink: Color
    @Composable get() = when (this) {
        Subject.Now, Subject.Applied -> MaterialTheme.colorScheme.primary
        Subject.Later, Subject.Outdated -> MaterialTheme.colorScheme.onSurfaceVariant
    }

// While a workout is open a routine waits for its next one, and what is asked of this workout comes first.
private fun Proposal.subject(isWorkoutOpen: Boolean): Subject = when (target) {
    is ProposalTarget.OfRoutine -> if (isWorkoutOpen) Subject.Later else Subject.Now
    is ProposalTarget.OfWorkout -> Subject.Now
}

@Composable
private fun Proposal.suggested(isWorkoutOpen: Boolean): String? {
    if (isRemoval) return stringResource(R.string.remove_a_routine)

    val count = countOfChanges?.let { counted(OfCoach.plurals.suggested_changes, it) }
    return listOfNotNull(count, begins(isWorkoutOpen)).joinToString(" · ").ifEmpty { null }
}

// When it would begin to hold, where a workout is open.
@Composable
internal fun Proposal.begins(isWorkoutOpen: Boolean): String? = when (target) {
    is ProposalTarget.OfRoutine -> if (isWorkoutOpen) stringResource(R.string.next_time) else null
    is ProposalTarget.OfWorkout -> stringResource(R.string.now_in_workout)
}

@Composable
private fun Proposal.inSentence(): String = when (target) {
    is ProposalTarget.OfRoutine -> target.name()
    is ProposalTarget.OfWorkout -> stringResource(R.string.this_workout_in_sentence)
}

@Composable
internal fun Proposal.applied(): String =
    stringResource(if (isRemoval) R.string.applied_removal else R.string.applied_what, inSentence())

@Composable
internal fun Proposal.rejected(): String = stringResource(R.string.rejected_what, inSentence())

@Composable
internal fun Card(modifier: Modifier = Modifier, what: @Composable () -> Unit) {
    val colours = MaterialTheme.colorScheme

    Surface(modifier.fillMaxWidth(), shape = MaterialTheme.shapes.large, color = colours.surfaceContainerLow, contentColor = colours.onSurface) {
        Column(Modifier.padding(horizontal = Space.side)) { what() }
    }
}

@Composable
internal fun Head(subject: Subject, title: String, line: String?, isDimmed: Boolean = false) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier.fillMaxWidth().padding(top = Space.side, bottom = Space.line).semantics(mergeDescendants = true) { heading() },
        Arrangement.spacedBy(Space.line),
    ) {
        Icon(painterResource(subject.symbol), contentDescription = null, tint = subject.ink)
        Column {
            Text(title, color = if (isDimmed) quiet else MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.titleMedium)
            line?.let { Text(it, color = quiet, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

// The first of them, and the rest behind a line that opens them. Once all are shown, so is how much it leaves alone.
@Composable
private fun ShortChanges(proposal: Proposal, reader: ProposalReader, isDimmed: Boolean, onReview: (() -> Unit)? = null) {
    val changes = proposal.shownChanges(reader)
    val more = changes.drop(AT_FIRST)
    var isOpen by rememberSaveable { mutableStateOf(false) }

    if (changes.isEmpty()) return

    HorizontalDivider()
    ChangeLines(changes.take(AT_FIRST), isDimmed, onReview)

    if (more.isNotEmpty()) {
        HorizontalDivider()
        MoreLine(more.size, isOpen) { isOpen = !isOpen }
        if (!isOpen) return

        HorizontalDivider()
        ChangeLines(more, isDimmed, onReview)
    }
    if (proposal.unchanged > 0) {
        HorizontalDivider()
        Text(
            unchangedWords(proposal.unchanged),
            Modifier.padding(start = 24.dp + Space.line, top = Space.line, bottom = Space.line),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

@Composable
private fun MoreLine(count: Int, isOpen: Boolean, onTap: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onTap).padding(vertical = Space.line),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            if (isOpen) stringResource(R.string.show_less) else counted(R.plurals.more_changes, count),
            Modifier.weight(1f),
            color = MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.bodyLarge,
        )
        Icon(painterResource(if (isOpen) Design.drawable.keyboard_arrow_down else Design.drawable.chevron_right), contentDescription = null)
    }
}

// The account did not follow an Apply, and the person can answer it once more.
@Composable
internal fun NotAppliedLine(words: String, modifier: Modifier = Modifier) {
    val ink = MaterialTheme.colorScheme.error

    Row(
        modifier
            .fillMaxWidth()
            .padding(bottom = Space.line)
            .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(Space.line),
    ) {
        Box(Modifier.width(24.dp), Alignment.Center) {
            Icon(painterResource(Design.drawable.warning), contentDescription = null, Modifier.size(20.dp), ink)
        }
        Text(words, color = ink, style = MaterialTheme.typography.bodyMedium)
    }
}

// One line where a card stood: it was rejected, or is gone.
@Composable
internal fun QuietProposalLine(words: String) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).semantics(mergeDescendants = true) {},
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(Design.drawable.close), contentDescription = null, tint = quiet)
        Text(words, color = quiet, style = MaterialTheme.typography.bodyMedium)
    }
}
