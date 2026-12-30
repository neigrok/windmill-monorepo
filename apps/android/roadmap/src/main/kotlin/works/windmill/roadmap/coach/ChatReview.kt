package works.windmill.roadmap.coach

import androidx.compose.material3.SnackbarDuration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.read
import works.windmill.design.over.rememberCopy
import works.windmill.design.pages.whileOpen
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalEnd
import works.windmill.roadmap.coach.proposal.ProposalWork
import works.windmill.roadmap.coach.proposal.ReviewActs
import works.windmill.roadmap.coach.proposal.ReviewPage
import works.windmill.roadmap.coach.proposal.words
import works.windmill.roadmap.kept.listing
import works.windmill.roadmap.roadmapTitle

// The review of a proposal over the conversation that it was made in, or the record of one that is applied.
@Composable
internal fun ChatReview(open: OpenCoach, place: ChatPlace) {
    val id = whileOpen(open.review) ?: return
    val conversation = whileOpen(open.talk.conversation) ?: return
    val work = place.coach.proposals
    val read = read(place.coach.talks, id, isInSight = open.review != null) { proposal(conversation, id) }

    ReviewPage(
        id,
        read,
        notRead = stringResource(roadmapCoachWords(subject = null).notRead),
        roadmapTitle = { roadmapTitle(place.roadmaps.listing(it)?.title) },
        ReviewActs(
            underWay = work.underWay,
            onApply = { work.apply(conversation, it) },
            onReject = { work.reject(conversation, id) },
            onCopy = rememberCopy(place.snacks),
            onReadAgain = place.coach.work::readAgain,
            onBack = place.pages::leaveChat,
        ),
        place.snackbar,
    )
}

// Tells what became of a proposal, and leaves its review once that is what was asked for.
@Composable
@Suppress("DEPRECATION")
internal fun AnsweredProposals(open: OpenCoach?, place: ChatPlace) {
    val work = place.coach.proposals
    val outcome = work.outcome
    val view = LocalView.current
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()

    val told = when (val end = outcome?.end) {
        is ProposalEnd.Stands -> end.standing.words()
        is ProposalEnd.Refused -> end.why.words()
        ProposalEnd.NotWritten -> stringResource(R.string.not_saved)
        null -> null
    }

    LaunchedEffect(outcome) {
        if (outcome == null) return@LaunchedEffect

        val id = outcome.act.proposal
        val isReviewed = open?.review == id
        haptics.performHapticFeedback(if (outcome.isDone) HapticFeedbackType.Confirm else HapticFeedbackType.Reject)
        if (outcome.isDone) {
            if (isReviewed) place.pages.leaveChat()
            (outcome.act as? ProposalWork.Act.Apply)?.let { place.pages.showFirstOf(it.open.read) }
        }

        // What the review or the card in sight says itself is told to TalkBack alone.
        val saysItself = when (outcome.end) {
            is ProposalEnd.Stands -> (isReviewed && !outcome.isDone) || place.inSight.has { it is RoadmapPart.Proposed && it.proposal.id == id }
            is ProposalEnd.Refused -> isReviewed
            ProposalEnd.NotWritten -> false
        }
        place.snacks.currentSnackbarData?.dismiss()
        when {
            told == null -> Unit
            saysItself -> view.announceForAccessibility(told)
            else -> scope.launch { place.snacks.showSnackbar(told, duration = SnackbarDuration.Long) }
        }
        work.take(outcome)
    }
}

// Whoever goes back to the roadmap from here finds the first of its new steps there.
private fun RoadmapPages.showFirstOf(applied: Proposal) {
    if (open.shown == applied.roadmap) applied.added?.let(::reveal)
}
