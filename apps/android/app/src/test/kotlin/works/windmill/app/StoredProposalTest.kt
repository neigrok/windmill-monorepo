package works.windmill.app

import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.core.Follower as StoredFollower
import works.windmill.core.GoneStep as StoredGone
import works.windmill.core.ProposedChange as StoredChange
import works.windmill.core.ProposedDetails as StoredDetails
import works.windmill.core.ProposedHeadline
import works.windmill.core.ProposedStep
import works.windmill.core.ProposedSubject
import works.windmill.core.Recolored
import works.windmill.core.RemovalCost as StoredCost
import works.windmill.core.Rewritten as StoredRewritten
import works.windmill.core.RoadmapCounts
import works.windmill.core.RoadmapHue
import works.windmill.core.RoadmapProposal
import works.windmill.core.RoadmapProposalCard
import works.windmill.core.RoadmapProposalRefusal
import works.windmill.core.RoadmapProposalState
import works.windmill.core.StepLink as StoredLink
import works.windmill.core.WordsBefore as StoredWords
import works.windmill.roadmap.coach.proposal.Follower
import works.windmill.roadmap.coach.proposal.GoneStep
import works.windmill.roadmap.coach.proposal.Headline
import works.windmill.roadmap.coach.proposal.NamedStep
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalInShort
import works.windmill.roadmap.coach.proposal.ProposalRefusal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposedChange
import works.windmill.roadmap.coach.proposal.ProposedDetails
import works.windmill.roadmap.coach.proposal.RemovalCost
import works.windmill.roadmap.coach.proposal.Rewritten
import works.windmill.roadmap.coach.proposal.WordsBefore
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.StepLink

// What the library gives, as the review is given it.
class StoredProposalTest {
    private fun proposal(
        state: RoadmapProposalState = RoadmapProposalState.PENDING,
        isUnfinished: Boolean = false,
        refusal: RoadmapProposalRefusal? = null,
        changes: List<StoredDetails> = emptyList(),
        hasGraph: Boolean = true,
    ): Proposal {
        val after = RoadmapCounts(done = 1u, total = 4u)
        return shownProposal(
            RoadmapProposal(
                "p1",
                "big",
                state,
                isUndone = false,
                isUnfinished,
                hasGraph,
                refusal,
                after,
                changes,
                deleted = listOf("Last task", ""),
            ),
        )
    }

    @Test
    fun `each change is said first by what it does most, and what has no name is none`() {
        val headlines = listOf(
            ProposedHeadline.AddsKind to Headline.AddsKind,
            ProposedHeadline.RenamesKind("House") to Headline.RenamesKind("House"),
            ProposedHeadline.RenamesKind(from = null) to Headline.RenamesKind(from = null),
            ProposedHeadline.RecolorsKind to Headline.RecolorsKind,
            ProposedHeadline.Adds to Headline.Adds,
            ProposedHeadline.Splits(2u) to Headline.Splits(2),
            ProposedHeadline.Removes to Headline.Removes,
            ProposedHeadline.TakesIn("") to Headline.TakesIn(step = null),
            ProposedHeadline.Follows(ProposedStep("Big task", isNew = true)) to Headline.Follows(NamedStep("Big task", isNew = true)),
            ProposedHeadline.FollowsSeveral(3u) to Headline.FollowsSeveral(3),
            ProposedHeadline.Leaves("Big task") to Headline.Leaves("Big task"),
            ProposedHeadline.LeavesSeveral(2u) to Headline.LeavesSeveral(2),
            ProposedHeadline.Renames("Big task") to Headline.Renames("Big task"),
            ProposedHeadline.Describes to Headline.Describes,
            ProposedHeadline.ChangesLinks to Headline.ChangesLinks,
            ProposedHeadline.Moves("House") to Headline.Moves("House"),
            ProposedHeadline.MarksDone to Headline.MarksDone,
            ProposedHeadline.MarksNotDone to Headline.MarksNotDone,
        )
        val first = headlines.map { StoredChange("Small task", it.first) }
        val held = RoadmapProposalCard("p1", "big", RoadmapProposalState.APPLIED, isUndone = true, count = 18u, first)

        val told = headlines.map { ProposedChange("Small task", it.second) }
        assertEquals(ProposalInShort("p1", "big", ProposalStanding.Undone, 18, told), shownCard(held))
    }

    @Test
    fun `all that a proposal does to a step is there, with the words that it had`() {
        val link = StoredLink("https://example.com/list", "Checklist", "example.com", opens = null)
        val words = StoredWords("All day", "Ask the neighbour", listOf("Buy nails"), sharedLinks = listOf(link), ownLinks = emptyList())
        val held = StoredDetails(
            StoredChange("Big task", ProposedHeadline.Removes),
            ProposedSubject.Step("big-task"),
            isRemoved = true,
            renamed = "Bigger task",
            described = StoredRewritten("All day", "Half a day"),
            hasNewLinks = true,
            kind = "House",
            requires = listOf(ProposedStep("Small task", isNew = false)),
            drops = listOf(ProposedStep("Last task", isNew = false)),
            isMarkedDone = true,
            merged = listOf(StoredGone("Tiny task", words)),
            parts = listOf(ProposedStep("", isNew = true)),
            hue = Recolored(from = null, RoadmapHue.SKY),
            cost = StoredCost(isDone = true, listOf(StoredFollower("Next task", listOf("Small task", "")))),
            unlocks = 2u,
            before = words,
        )
        val ofKind = held.copy(touched = ProposedSubject.Kind("house"), renamed = "Big task", hue = null)

        val before = WordsBefore(
            "All day",
            "Ask the neighbour",
            listOf("Buy nails"),
            sharedLinks = listOf(StepLink("https://example.com/list", "Checklist", "example.com", opens = null)),
        )
        val told = ProposedDetails(
            ProposedChange("Big task", Headline.Removes),
            "big-task",
            isRemoved = true,
            was = "Bigger task",
            described = Rewritten("All day", "Half a day"),
            hasNewLinks = true,
            kind = "House",
            requires = listOf(NamedStep("Small task")),
            drops = listOf(NamedStep("Last task")),
            isMarkedDone = true,
            merged = listOf(GoneStep("Tiny task", before)),
            parts = listOf(NamedStep(name = null, isNew = true)),
            isRecoloured = true,
            cost = RemovalCost(isDone = true, listOf(Follower("Next task", listOf("Small task", null)))),
            unlocks = 2,
            before = before,
        )
        val changes = listOf(told, told.copy(step = null, was = null, isRecoloured = false))
        val whole = Proposal("big", ProposalStanding.Waiting, changes, after = Counts(done = 1, total = 4), deleted = listOf("Last task", null))
        assertEquals(whole, proposal(changes = listOf(held, ofKind)))
    }

    @Test
    fun `one that waits says why it cannot be applied, and while an earlier act is not all written, that`() {
        val refusals = RoadmapProposalRefusal.entries.map { proposal(refusal = it).refusal }
        assertEquals(ProposalRefusal.entries, refusals)

        assertEquals(ProposalRefusal.RoadmapBusy, proposal(isUnfinished = true).refusal)
        assertEquals(ProposalRefusal.RoadmapGone, proposal(isUnfinished = true, refusal = RoadmapProposalRefusal.ROADMAP_GONE).refusal)
        assertEquals(null, proposal(RoadmapProposalState.APPLIED, isUnfinished = true).refusal)
        assertEquals(null, proposal().refusal)
        assertEquals(listOf(true, false), listOf(proposal(), proposal(hasGraph = false)).map { it.hasGraph })
    }
}
