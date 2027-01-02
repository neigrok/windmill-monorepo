package works.windmill.roadmap.coach.proposal

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.coach.Read
import works.windmill.coach.told
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.TwoChoices
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage

internal class ReviewActs(
    val underWay: ProposalWork.Act?,
    val onApply: (OpenProposal) -> Unit,
    val onReject: () -> Unit,
    val onCopy: (words: String) -> Unit,
    val onReadAgain: () -> Unit,
    val onBack: () -> Unit,
)

// All that a proposal does to its roadmap, on the map or in words, and under it whether it shall be so. An applied one is
// its own record, with nothing left to decide. Where the roadmap is not here there is no map, and the words stand alone.
@Composable
internal fun ReviewPage(
    id: String,
    read: Read<FoundProposal>,
    notRead: String,
    roadmapTitle: @Composable (roadmap: String) -> String,
    acts: ReviewActs,
    snackbar: @Composable () -> Unit,
) {
    val open = (read.told as? FoundProposal.Open)?.proposal
    val proposal = open?.read
    val hasGraph = proposal?.hasGraph == true
    // The words that a record holds stand nowhere else, so it opens on them.
    var chosen by rememberSaveable(id) { mutableStateOf<Boolean?>(null) }
    val inWords = !hasGraph || (chosen ?: (proposal?.isRecord == true))

    RoomPage(
        bar = { TopBar(proposal?.let { roadmapTitle(it.roadmap) }, line = proposal?.title(), lead = { BackButton(acts.onBack) }) },
        foot = { if (open != null) ReviewFoot(open, acts) },
        snackbar = snackbar,
    ) { inside ->
        Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
            when {
                open != null -> Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                    if (hasGraph) {
                        TwoChoices(
                            stringResource(R.string.graph),
                            stringResource(R.string.changes),
                            isSecond = inWords,
                            onChoose = { chosen = it },
                            Modifier.widthIn(max = ColumnWidth).padding(start = Space.side, end = Space.side, bottom = Space.close),
                            overPage = true,
                        )
                    }
                    if (inWords) ProposedChanges(open.read, acts.onCopy) else ProposalMap(open, onChanges = { chosen = true })
                }
                read.told == FoundProposal.Gone -> StatePage(StateSymbol.Gone, stringResource(OfCoach.string.proposal_gone))
                read == Read.Unread -> UnreadPage(notRead, acts.onReadAgain)
                else -> LoadingPage()
            }
        }
    }
}

@Composable
private fun ReviewFoot(open: OpenProposal, acts: ReviewActs) {
    val proposal = open.read
    val reason = proposal.reason()
    val isWaiting = proposal.standing == ProposalStanding.Waiting
    if (reason == null && !isWaiting) return

    Foot {
        reason?.let {
            Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
        if (isWaiting) {
            val isFree = acts.underWay == null
            val apply = when {
                acts.underWay is ProposalWork.Act.Apply -> ButtonState.Working
                isFree && proposal.refusal != ProposalRefusal.RoadmapGone -> ButtonState.Enabled
                else -> ButtonState.Disabled
            }

            TwoAnswers(
                no = {
                    Button(stringResource(OfCoach.string.reject), acts.onReject, state = if (isFree) ButtonState.Enabled else ButtonState.Disabled)
                },
                yes = { Button(stringResource(OfCoach.string.apply), { acts.onApply(open) }, style = ButtonStyle.Filled, state = apply) },
            )
        }
    }
}
