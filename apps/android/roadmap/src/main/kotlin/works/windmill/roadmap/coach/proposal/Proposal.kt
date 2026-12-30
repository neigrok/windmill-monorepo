package works.windmill.roadmap.coach.proposal

import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.ProposedGraph
import works.windmill.roadmap.kept.StepLink

// Where a proposal of Coach's stands. One that was applied can be undone on the web.
enum class ProposalStanding { Waiting, Applied, Undone, Rejected, Replaced, Outdated }

// Why one that waits cannot be applied yet, or any more.
enum class ProposalRefusal { Gone, RoadmapGone, RoadmapArriving, RoadmapBusy, RoadmapFull }

// A proposal as the answer that made it shows it: how many changes it asks for, and the first of them.
data class ProposalInShort(
    val id: String,
    val roadmap: String,
    val standing: ProposalStanding,
    val count: Int,
    val first: List<ProposedChange>,
)

// All that a proposal does to one step or one kind, in one line. Whatever has no name of its own is none here.
data class ProposedChange(val name: String?, val headline: Headline)

// What is said first of a step or a kind that a proposal changes.
sealed interface Headline {
    data object AddsKind : Headline

    // Without the name before, where this phone never had it.
    data class RenamesKind(val from: String?) : Headline

    data object RecolorsKind : Headline

    data object Adds : Headline

    data class Splits(val parts: Int) : Headline

    data object Removes : Headline

    data class TakesIn(val step: String?) : Headline

    data class Follows(val step: NamedStep) : Headline

    data class FollowsSeveral(val steps: Int) : Headline

    data class Leaves(val step: String?) : Headline

    data class LeavesSeveral(val steps: Int) : Headline

    data class Renames(val from: String?) : Headline

    data object Describes : Headline

    data object ChangesLinks : Headline

    data class Moves(val kind: String?) : Headline

    data object MarksDone : Headline

    data object MarksNotDone : Headline
}

// A step that a change names beside its own, which may be one that the proposal adds.
data class NamedStep(val name: String?, val isNew: Boolean = false)

// A proposal as a person reads it, before they decide and as the record afterwards.
data class Proposal(
    val roadmap: String,
    val standing: ProposalStanding,
    val changes: List<ProposedDetails>,
    val refusal: ProposalRefusal? = null,
    // How far the roadmap would be. None of one that cannot be applied, or is decided.
    val after: Counts? = null,
    // The names of the steps it speaks of that were deleted since.
    val deleted: List<String?> = emptyList(),
    // Not of one whose roadmap is not on this phone, or not any more.
    val hasGraph: Boolean = true,
) {
    val isRecord get() = standing == ProposalStanding.Applied

    // The first of the steps it adds.
    val added: String? get() = changes.firstOrNull { it.change.headline == Headline.Adds }?.step
}

// All that a proposal does to one step or one kind.
data class ProposedDetails(
    val change: ProposedChange,
    // None of a kind.
    val step: String? = null,
    val isRemoved: Boolean = false,
    // Its name before.
    val was: String? = null,
    val described: Rewritten? = null,
    val hasNewLinks: Boolean = false,
    // What the kind is called that the step comes to be of.
    val kind: String? = null,
    // The steps it follows from then on, and those it follows no more.
    val requires: List<NamedStep> = emptyList(),
    val drops: List<NamedStep> = emptyList(),
    val isMarkedDone: Boolean? = null,
    // The steps that fold into it, and those it splits into.
    val merged: List<GoneStep> = emptyList(),
    val parts: List<NamedStep> = emptyList(),
    val isRecoloured: Boolean = false,
    val cost: RemovalCost? = null,
    // Of a step that follows another no more: how many open once it is done.
    val unlocks: Int? = null,
    val before: WordsBefore? = null,
)

data class Rewritten(val from: String, val to: String)

// A step that folds into another.
data class GoneStep(val name: String?, val before: WordsBefore? = null)

// What it costs that a step goes, its done mark among it.
data class RemovalCost(val isDone: Boolean, val followers: List<Follower>)

// A step that followed one that goes, and what it follows then.
data class Follower(val name: String?, val follows: List<String?>)

// What the person has under a step that goes, or that something else takes the place of.
data class WordsBefore(
    val description: String = "",
    val note: String = "",
    val subtasks: List<String> = emptyList(),
    // Those that everybody sees, and the person's own.
    val sharedLinks: List<StepLink> = emptyList(),
    val ownLinks: List<StepLink> = emptyList(),
)

// A proposal at one moment. It is applied as it was read there.
interface OpenProposal {
    val id: String
    val read: Proposal

    // None where the steps cannot be seated.
    suspend fun graph(): ProposedGraph?
}

sealed interface FoundProposal {
    data class Open(val proposal: OpenProposal) : FoundProposal

    // It went with its conversation or with its roadmap.
    data object Gone : FoundProposal
}
