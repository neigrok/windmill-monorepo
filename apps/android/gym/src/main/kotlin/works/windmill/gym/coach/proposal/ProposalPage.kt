package works.windmill.gym.coach.proposal

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.coach.Read
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.SectionHead
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.gym.R
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.Proposals
import works.windmill.gym.coach.Verdict
import works.windmill.gym.log.notOnAccountYet
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.routines.counted
import works.windmill.gym.workout.NotRead

internal class ReviewActs(
    val underWay: Verdict?,
    val onApply: (Proposal) -> Unit,
    val onReject: (Proposal) -> Unit,
    val onReadAgain: () -> Unit,
    val onBack: () -> Unit,
)

// All that a proposal changes, and under it whether it shall be so.
@Composable
internal fun ProposalPage(
    id: ProposalId,
    read: Read<Proposals>,
    reader: ProposalReader,
    acts: ReviewActs,
    isWorkoutOpen: Boolean,
    snackbar: @Composable () -> Unit,
) {
    val proposals = (read as? Read.Told)?.value
    val proposal = proposals?.find(id)

    PageColumn(
        bar = {
            TopBar(
                proposal?.target?.name() ?: stringResource(R.string.proposal),
                line = proposal?.origin(reader.dates),
                lead = { BackButton(acts.onBack) },
            )
        },
        snackbar = snackbar,
        foot = { if (proposal?.standing == ProposalStanding.Waiting) Decisions(proposal, acts) },
    ) { inside ->
        Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
            when {
                proposal != null -> WholeProposal(proposal, reader, isWorkoutOpen, Modifier.align(Alignment.TopStart))
                read == Read.Waiting -> LoadingPage()
                proposals == null -> NotRead(acts.onReadAgain)
                proposals.isWhole -> StatePage(StateSymbol.Gone, stringResource(OfCoach.string.proposal_gone))
                else -> QuietLine(stringResource(R.string.history_needs_a_connection), Modifier.padding(Space.side))
            }
        }
    }
}

@Composable
private fun Decisions(proposal: Proposal, acts: ReviewActs) {
    val apply = when {
        acts.underWay == Verdict.Apply -> ButtonState.Working
        acts.underWay != null -> ButtonState.Disabled
        else -> ButtonState.Enabled
    }
    val reject = if (acts.underWay == null) ButtonState.Enabled else ButtonState.Disabled

    val no = @Composable { Button(stringResource(OfCoach.string.reject), { acts.onReject(proposal) }, state = reject) }
    val yes = @Composable { modifier: Modifier ->
        Button(
            stringResource(if (proposal.isRemoval) R.string.remove else OfCoach.string.apply),
            { acts.onApply(proposal) },
            modifier,
            if (proposal.isRemoval) ButtonStyle.NeutralDanger else ButtonStyle.Filled,
            state = apply,
        )
    }

    Foot {
        if (largeText) {
            TwoAnswers(no, yes = { yes(Modifier) })
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                no()
                yes(Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun WholeProposal(proposal: Proposal, reader: ProposalReader, isWorkoutOpen: Boolean, modifier: Modifier) {
    val changes = proposal.shownChanges(reader)
    val isDimmed = proposal.standing is ProposalStanding.Outdated

    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.side, vertical = Space.close)) {
        when (val standing = proposal.standing) {
            ProposalStanding.Waiting -> proposal.notApplied?.let { NotAppliedLine(proposal.words(it)) }
            is ProposalStanding.Outdated -> Card {
                val reason = proposal.notApplied?.let { proposal.words(it) } ?: proposal.reason(standing.by, reader.program)

                Head(Subject.Outdated, stringResource(OfCoach.string.out_of_date), reason)
            }
            is ProposalStanding.Decided -> when (standing.verdict) {
                Verdict.Apply -> Card { Head(Subject.Applied, proposal.applied(), notOnAccountYet.takeIf { proposal.isUnanswered }) }
                Verdict.Dismiss -> QuietProposalLine(proposal.rejected())
            }
        }

        SectionHead(proposal.heading(changes.size, isWorkoutOpen), voice = HeadVoice.Quiet)
        Card { ChangeLines(changes, isDimmed) }
        if (proposal.unchanged > 0) {
            Text(
                unchangedWords(proposal.unchanged),
                Modifier.padding(horizontal = Space.side, vertical = Space.close),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
private fun Proposal.heading(shown: Int, isWorkoutOpen: Boolean): String {
    if (isRemoval) return stringResource(R.string.remove_a_routine)

    val count = counted(OfCoach.plurals.count_of_changes, countOfChanges ?: shown)
    val begins = if (standing == ProposalStanding.Waiting) begins(isWorkoutOpen) else null
    return listOfNotNull(count, begins).joinToString(" · ")
}

// What a person is asked before their routine goes.
@Composable
internal fun RemovalQuestion(proposal: Proposal, onRemove: () -> Unit, onNo: () -> Unit) {
    val routine = proposal.target.name()

    Dialog(
        stringResource(R.string.remove_question, routine),
        yes = Answer(stringResource(R.string.remove_routine), destroys = true, act = onRemove),
        onNo = onNo,
        text = stringResource(R.string.suggested_this, proposal.author.words(), routine),
        no = stringResource(Design.string.cancel),
    )
}
