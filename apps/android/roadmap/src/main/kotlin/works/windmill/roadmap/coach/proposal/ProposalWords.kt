package works.windmill.roadmap.coach.proposal

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.counted
import works.windmill.roadmap.deleting.goes
import works.windmill.roadmap.deleting.listed
import works.windmill.roadmap.kept.Belongings
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.listed
import works.windmill.roadmap.stepTitle

// How many changes it asks for, or how many it has made.
@Composable
internal fun Proposal.title(): String =
    counted(if (isRecord) R.plurals.changes_applied else OfCoach.plurals.suggested_changes, changes.size)

// How it was decided. While it waits there is nothing to say.
@Composable
internal fun ProposalStanding.words(): String? = when (this) {
    ProposalStanding.Waiting -> null
    ProposalStanding.Applied -> stringResource(OfCoach.string.proposal_applied)
    ProposalStanding.Undone -> stringResource(R.string.undone)
    ProposalStanding.Rejected -> stringResource(OfCoach.string.proposal_rejected)
    ProposalStanding.Replaced -> stringResource(R.string.newer_suggestion)
    ProposalStanding.Outdated -> stringResource(R.string.roadmap_changed_since)
}

@Composable
internal fun ProposalRefusal.words(): String = stringResource(
    when (this) {
        ProposalRefusal.Gone -> OfCoach.string.proposal_gone
        ProposalRefusal.RoadmapGone -> R.string.roadmap_deleted_elsewhere
        ProposalRefusal.RoadmapArriving -> R.string.roadmap_arriving
        ProposalRefusal.RoadmapBusy -> R.string.last_change_waits
        ProposalRefusal.RoadmapFull -> R.string.roadmap_at_its_limit
    },
)

// Why it is not applied, or not applied yet.
@Composable
internal fun Proposal.reason(): String? = when (standing) {
    ProposalStanding.Waiting -> refusal?.words()
    ProposalStanding.Applied -> null
    ProposalStanding.Outdated -> when (deleted.size) {
        0 -> standing.words()
        1 -> stringResource(R.string.step_deleted_since, stepTitle(deleted.single()))
        else -> stringResource(R.string.steps_deleted_since, names(deleted))
    }
    ProposalStanding.Undone, ProposalStanding.Rejected, ProposalStanding.Replaced -> standing.words()
}

@get:DrawableRes
internal val Headline.symbol: Int
    get() = when (this) {
        Headline.AddsKind, is Headline.RenamesKind, Headline.RecolorsKind, is Headline.Moves -> Design.drawable.palette
        Headline.Adds -> Design.drawable.add
        is Headline.Splits -> Design.drawable.call_split
        Headline.Removes -> Design.drawable.remove
        is Headline.TakesIn -> Design.drawable.call_merge
        is Headline.Follows, is Headline.FollowsSeveral, is Headline.Leaves, is Headline.LeavesSeveral -> Design.drawable.link
        is Headline.Renames, Headline.Describes, Headline.ChangesLinks -> Design.drawable.edit
        Headline.MarksDone, Headline.MarksNotDone -> Design.drawable.check_circle
    }

// A change in one line by itself.
@Composable
internal fun ProposedChange.line(): String {
    val name = title()

    return when (headline) {
        Headline.AddsKind -> stringResource(R.string.adds_kind, name)
        is Headline.RenamesKind -> renamed(headline.from, name, R.string.renames_kind, R.string.renames_kind_to)
        Headline.RecolorsKind -> stringResource(R.string.recolors, name)
        Headline.Adds -> stringResource(R.string.adds_step, name)
        is Headline.Splits -> counted(R.plurals.splits_step, name, headline.parts)
        Headline.Removes -> stringResource(R.string.removes_step, name)
        is Headline.TakesIn -> stringResource(R.string.merges_step, stepTitle(headline.step), name)
        is Headline.Follows ->
            if (headline.step.isNew) stringResource(R.string.follows_new_step, name)
            else stringResource(R.string.follows_step, name, stepTitle(headline.step.name))
        is Headline.FollowsSeveral ->
            if (headline.steps == 2) stringResource(R.string.follows_both, name)
            else counted(R.plurals.follows_several, name, headline.steps)
        is Headline.Leaves -> stringResource(R.string.no_longer_follows, name, stepTitle(headline.step))
        is Headline.LeavesSeveral -> counted(R.plurals.no_longer_follows_several, name, headline.steps)
        is Headline.Renames -> renamed(headline.from, name, R.string.renames_step, R.string.renames_step_to)
        Headline.Describes -> stringResource(R.string.rewrites_description, name)
        Headline.ChangesLinks -> stringResource(R.string.changes_links_of, name)
        is Headline.Moves -> stringResource(R.string.moves_step, name, kindTitle(headline.kind))
        Headline.MarksDone -> stringResource(R.string.marks_done, name)
        Headline.MarksNotDone -> stringResource(R.string.marks_not_done, name)
    }
}

@Composable
internal fun ProposedChange.title(): String = when (headline) {
    Headline.AddsKind, is Headline.RenamesKind, Headline.RecolorsKind -> kindTitle(name)
    Headline.Adds, is Headline.Splits, Headline.Removes, is Headline.TakesIn, is Headline.Follows, is Headline.FollowsSeveral,
    is Headline.Leaves, is Headline.LeavesSeveral, is Headline.Renames, Headline.Describes, Headline.ChangesLinks,
    is Headline.Moves, Headline.MarksDone, Headline.MarksNotDone,
    -> stepTitle(name)
}

// The same under the name of what it changes. A record says what has been done.
@Composable
internal fun Headline.words(isRecord: Boolean): String = when (this) {
    Headline.AddsKind -> stringResource(R.string.new_kind)
    is Headline.RenamesKind -> stringResource(R.string.kind_renamed)
    Headline.RecolorsKind -> stringResource(R.string.kind_recolored)
    Headline.Adds -> stringResource(R.string.new_step)
    is Headline.Splits -> counted(R.plurals.split_into, parts)
    Headline.Removes -> stringResource(if (isRecord) R.string.removed else R.string.remove_step)
    is Headline.TakesIn -> stringResource(R.string.takes_in_step, stepTitle(step))
    is Headline.Follows, is Headline.FollowsSeveral, is Headline.Leaves, is Headline.LeavesSeveral ->
        stringResource(R.string.requires_changed)
    is Headline.Renames -> stringResource(R.string.was_renamed)
    Headline.Describes -> stringResource(R.string.description_rewritten)
    Headline.ChangesLinks -> stringResource(R.string.links_were_changed)
    is Headline.Moves -> stringResource(R.string.kind_changed)
    Headline.MarksDone -> stringResource(R.string.is_marked_done)
    Headline.MarksNotDone -> stringResource(R.string.is_marked_not_done)
}

// What is so under a change. One that its label says whole has no value.
internal data class Fact(val label: String, val value: String? = null)

// All that the change comes to and its head does not say already.
@Composable
internal fun ProposedDetails.facts(isRecord: Boolean): List<Fact> = buildList {
    val headline = change.headline
    val isNew = headline == Headline.Adds || headline == Headline.AddsKind
    val saysMark = headline == Headline.MarksDone || headline == Headline.MarksNotDone

    kind?.let { add(Fact(stringResource(R.string.kind), it)) }
    if (requires.isNotEmpty()) add(Fact(stringResource(R.string.requires), names(requires.map { it.name })))
    for (drop in drops) {
        val removes = stringResource(if (isRecord) R.string.removed else R.string.removes)
        add(Fact(removes, stringResource(R.string.link_from, stepTitle(drop.name))))
    }
    // A kind's is in the line of its card, as on the iPhone.
    if (headline !is Headline.RenamesKind) was?.let { add(Fact(stringResource(R.string.was), it)) }
    if (isRecoloured && !isNew && headline != Headline.RecolorsKind) add(Fact(stringResource(R.string.kind_recolored)))
    if (hasNewLinks && headline != Headline.ChangesLinks) add(Fact(stringResource(R.string.links_were_changed)))
    if (merged.isNotEmpty()) add(Fact(stringResource(R.string.takes_in), names(merged.map { it.name })))
    if (parts.isNotEmpty()) add(Fact(stringResource(R.string.becomes), names(parts.map { it.name })))
    if (isMarkedDone != null && !saysMark) {
        val marked = stringResource(if (isMarkedDone) R.string.is_marked_done else R.string.is_marked_not_done)
        add(Fact(stringResource(R.string.progress), marked))
    }
    if (cost?.isDone == true) add(Fact(stringResource(R.string.progress), stringResource(R.string.done_mark_goes)))
    for (follower in cost?.followers.orEmpty()) {
        val follows = follower.follows
        val value = if (follows.isEmpty()) stringResource(R.string.follows_no_step) else stringResource(R.string.follows_steps, names(follows))
        add(Fact(stepTitle(follower.name), value))
    }
}

// What it costs, and what of the person's own goes with it.
@Composable
internal fun ProposedDetails.price(after: Counts?): String? = (costs(after) + goes()).joinToString(" ").ifEmpty { null }

@Composable
private fun ProposedDetails.costs(after: Counts?): List<String> {
    if (isRemoved && cost != null && after != null) {
        return listOf(stringResource(R.string.would_read, number(after.done), number(after.total)))
    }
    if (drops.isEmpty()) return emptyList()

    val loses = stringResource(if (drops.size == 1) R.string.link_loses_nothing else R.string.links_lose_nothing)
    val opens = when (unlocks) {
        null -> null
        0 -> stringResource(R.string.unlocks_nothing, change.title())
        1 -> stringResource(R.string.unlocks_one_step, change.title())
        else -> counted(R.plurals.unlocks_several, change.title(), unlocks)
    }
    return listOfNotNull(loses, opens)
}

@Composable
private fun ProposedDetails.goes(): List<String> {
    if (isRemoved) return listOfNotNull(before?.own?.goes())

    return merged.mapNotNull { gone -> gone.before?.own?.listed()?.let { stringResource(R.string.not_kept, stepTitle(gone.name), it) } }
}

private val WordsBefore.own get() = Belongings(hasNote = note.isNotBlank(), subtasks = subtasks.size, links = ownLinks.size)

// Words that a record shows, to be read and copied: those that stand now, or that stood before.
internal data class Passage(val label: String, val text: String, val isEarlier: Boolean)

// A description before and now, the links before others took their place, and all that a step had which is gone.
@Composable
internal fun ProposedDetails.passages(): List<Passage> = buildList {
    val earlier = stringResource(R.string.words_before)

    described?.let {
        add(Passage(earlier, it.from, isEarlier = true))
        add(Passage(stringResource(R.string.words_now), it.to, isEarlier = false))
    }
    if (isRemoved) before?.let { addAll(it.passages(of = null)) }
    else before?.let { add(Passage("${stringResource(R.string.links)} · $earlier", it.sharedLinks.words(), isEarlier = true)) }
    for (gone in merged) gone.before?.let { addAll(it.passages(of = stepTitle(gone.name))) }
}.filter { it.text.isNotBlank() }

@Composable
private fun WordsBefore.passages(of: String?): List<Passage> {
    val parts = listOf(
        R.string.description to description,
        R.string.step_note to note,
        R.string.subtasks to subtasks.joinToString("\n"),
        R.string.links to (sharedLinks + ownLinks).words(),
    )
    return parts.map { (label, text) -> Passage(listOfNotNull(of, stringResource(label)).joinToString(" · "), text, isEarlier = true) }
}

private fun List<StepLink>.words() = flatMap { listOf(it.title, it.url) }.filter { it.isNotBlank() }.joinToString("\n")

@Composable
private fun names(steps: List<String?>): String = listed(steps.map { stepTitle(it) })

@Composable
private fun kindTitle(name: String?): String = name ?: stringResource(R.string.kind)

@Composable
private fun renamed(from: String?, name: String, @StringRes sentence: Int, @StringRes withoutFrom: Int): String =
    if (from == null) stringResource(withoutFrom, name) else stringResource(sentence, from, name)

@Composable
private fun counted(sentence: Int, name: String, count: Int): String = pluralStringResource(sentence, count, name, number(count))
