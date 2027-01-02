package works.windmill.gym.coach.proposal

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.TwoAnswers
import works.windmill.gym.R
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.Verdict

// What one can say to a proposal, and what was said to one of them and has no end yet.
internal class ProposalActs(
    val underWay: CoachWork.Act.Decide?,
    val onApply: (Proposal) -> Unit,
    val onReject: (Proposal) -> Unit,
) {
    fun isApplying(proposal: Proposal): Boolean =
        underWay != null && underWay.proposal.id == proposal.id && underWay.verdict == Verdict.Apply
}

// Whether a proposal shall be so, asked on its card and on its page. While one is decided none takes another answer, and
// an Apply that is under way says so where it was given.
@Composable
internal fun ProposalAnswers(
    proposal: Proposal,
    acts: ProposalActs,
    @StringRes yes: Int,
    style: ButtonStyle,
    size: ButtonSize,
    modifier: Modifier = Modifier,
) {
    val isApplying = acts.isApplying(proposal)
    val free = if (acts.underWay == null) ButtonState.Enabled else ButtonState.Disabled
    val words = when {
        isApplying -> if (proposal.isRemoval) R.string.removing else R.string.applying
        proposal.notApplied != null -> Design.string.try_again
        else -> yes
    }

    TwoAnswers(
        no = { Button(stringResource(OfCoach.string.reject), { acts.onReject(proposal) }, size = size, state = free) },
        yes = {
            Button(
                stringResource(words),
                { acts.onApply(proposal) },
                style = style,
                size = size,
                state = if (isApplying) ButtonState.Working else free,
            )
        },
        modifier,
    )
}
