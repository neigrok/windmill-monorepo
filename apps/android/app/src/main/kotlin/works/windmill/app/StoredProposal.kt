package works.windmill.app

import works.windmill.core.HeldRoadmapProposal
import works.windmill.core.ProposedChange as StoredChange
import works.windmill.core.ProposedDetails as StoredDetails
import works.windmill.core.ProposedHeadline
import works.windmill.core.ProposedStep
import works.windmill.core.ProposedSubject
import works.windmill.core.RoadmapProposal
import works.windmill.core.RoadmapProposalCard
import works.windmill.core.RoadmapProposalRefusal
import works.windmill.core.RoadmapProposalState
import works.windmill.core.WordsBefore as StoredWords
import works.windmill.roadmap.coach.proposal.Follower
import works.windmill.roadmap.coach.proposal.GoneStep
import works.windmill.roadmap.coach.proposal.Headline
import works.windmill.roadmap.coach.proposal.NamedStep
import works.windmill.roadmap.coach.proposal.OpenProposal
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalInShort
import works.windmill.roadmap.coach.proposal.ProposalRefusal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposedChange
import works.windmill.roadmap.coach.proposal.ProposedDetails
import works.windmill.roadmap.coach.proposal.RemovalCost
import works.windmill.roadmap.coach.proposal.Rewritten
import works.windmill.roadmap.coach.proposal.WordsBefore
import works.windmill.roadmap.kept.ProposedGraph

// A proposal that the library keeps as it was read, for it is applied over that.
internal class StoredProposal(
    val held: HeldRoadmapProposal,
    stored: RoadmapProposal,
    private val phone: PhoneDevice,
    private val mapLane: PhoneDevice.Lane,
) : OpenProposal {
    override val id = stored.id
    override val read = shownProposal(stored)

    override suspend fun graph(): ProposedGraph? {
        val (graph, turn) = mapLane.ask { device ->
            val read = device.roadmapReviewGraph(held)
            read.graph?.let { shownGraph(it, mapLane) } to read.turn
        }
        phone.tell(turn)

        return graph
    }
}

internal fun shownCard(held: RoadmapProposalCard) =
    ProposalInShort(held.id, held.roadmap, shownStanding(held.state, held.isUndone), held.count.toInt(), held.first.map(::shownChange))

internal fun shownStanding(held: RoadmapProposalState, isUndone: Boolean): ProposalStanding = when (held) {
    RoadmapProposalState.PENDING -> ProposalStanding.Waiting
    RoadmapProposalState.REJECTED -> ProposalStanding.Rejected
    RoadmapProposalState.STALE -> ProposalStanding.Outdated
    RoadmapProposalState.REPLACED -> ProposalStanding.Replaced
    RoadmapProposalState.APPLIED -> if (isUndone) ProposalStanding.Undone else ProposalStanding.Applied
}

internal fun shownRefusal(held: RoadmapProposalRefusal): ProposalRefusal = when (held) {
    RoadmapProposalRefusal.GONE -> ProposalRefusal.Gone
    RoadmapProposalRefusal.ROADMAP_GONE -> ProposalRefusal.RoadmapGone
    RoadmapProposalRefusal.ROADMAP_ARRIVING -> ProposalRefusal.RoadmapArriving
    RoadmapProposalRefusal.ROADMAP_BUSY -> ProposalRefusal.RoadmapBusy
    RoadmapProposalRefusal.ROADMAP_FULL -> ProposalRefusal.RoadmapFull
}

// While an earlier act is not all written none comes over it, and applying would say so.
internal fun shownProposal(held: RoadmapProposal): Proposal {
    val waitsForEarlier = held.isUnfinished && held.state == RoadmapProposalState.PENDING

    return Proposal(
        held.roadmap,
        shownStanding(held.state, held.isUndone),
        held.changes.map(::shownDetails),
        held.refusal?.let(::shownRefusal) ?: ProposalRefusal.RoadmapBusy.takeIf { waitsForEarlier },
        held.after?.let(::shownCounts),
        held.deleted.map(::shownName),
        held.hasGraph,
    )
}

private fun shownDetails(held: StoredDetails): ProposedDetails {
    val label = held.change.label

    return ProposedDetails(
        shownChange(held.change),
        when (val touched = held.touched) {
            is ProposedSubject.Step -> touched.id
            is ProposedSubject.Kind -> null
        },
        held.isRemoved,
        was = held.renamed?.takeIf { it != label }?.let(::shownName),
        held.described?.let { Rewritten(it.from, it.to) },
        held.hasNewLinks,
        shownName(held.kind),
        held.requires.map(::shownNamed),
        held.drops.map(::shownNamed),
        held.isMarkedDone,
        held.merged.map { GoneStep(shownName(it.label), it.before?.let(::shownWords)) },
        held.parts.map(::shownNamed),
        isRecoloured = held.hue != null,
        held.cost?.let { cost ->
            RemovalCost(cost.isDone, cost.followers.map { Follower(shownName(it.label), it.follows.map(::shownName)) })
        },
        held.unlocks?.toInt(),
        held.before?.let(::shownWords),
    )
}

private fun shownWords(held: StoredWords) =
    WordsBefore(held.description, held.note, held.subtasks, held.sharedLinks.map(::shownLink), held.ownLinks.map(::shownLink))

private fun shownNamed(held: ProposedStep) = NamedStep(shownName(held.label), held.isNew)

private fun shownChange(held: StoredChange) = ProposedChange(shownName(held.label), shownHeadline(held.headline))

private fun shownHeadline(held: ProposedHeadline): Headline = when (held) {
    ProposedHeadline.AddsKind -> Headline.AddsKind
    is ProposedHeadline.RenamesKind -> Headline.RenamesKind(shownName(held.from))
    ProposedHeadline.RecolorsKind -> Headline.RecolorsKind
    ProposedHeadline.Adds -> Headline.Adds
    is ProposedHeadline.Splits -> Headline.Splits(held.parts.toInt())
    ProposedHeadline.Removes -> Headline.Removes
    is ProposedHeadline.TakesIn -> Headline.TakesIn(shownName(held.step))
    is ProposedHeadline.Follows -> Headline.Follows(shownNamed(held.step))
    is ProposedHeadline.FollowsSeveral -> Headline.FollowsSeveral(held.steps.toInt())
    is ProposedHeadline.Leaves -> Headline.Leaves(shownName(held.step))
    is ProposedHeadline.LeavesSeveral -> Headline.LeavesSeveral(held.steps.toInt())
    is ProposedHeadline.Renames -> Headline.Renames(shownName(held.from))
    ProposedHeadline.Describes -> Headline.Describes
    ProposedHeadline.ChangesLinks -> Headline.ChangesLinks
    is ProposedHeadline.Moves -> Headline.Moves(shownName(held.kind))
    ProposedHeadline.MarksDone -> Headline.MarksDone
    ProposedHeadline.MarksNotDone -> Headline.MarksNotDone
}
