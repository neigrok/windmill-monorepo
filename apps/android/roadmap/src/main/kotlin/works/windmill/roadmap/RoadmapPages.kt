package works.windmill.roadmap

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.Serializable
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.HELD_BY_WORK
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.lists.RoadmapDraft
import works.windmill.roadmap.steps.PastedText
import works.windmill.roadmap.steps.StepDraft

private const val LONGEST_KEPT = 100_000

// The groups that have a page of their own over the Board.
enum class BoardGroup { Locked, Done }

@Serializable
data class Finding(val words: String = "", val kind: Hue? = null) {
    val looksForNothing get() = words.isBlank() && kind == null
}

// A step's Details, and the list of its that stands over them.
@Serializable
data class OpenDetails(val step: String, val list: StepList? = null)

enum class StepList { Requires, Opens, Links }

// What a person has open in the room, and all that was typed there. Android keeps it for an app it has ended, by these
// names. The last of `roadmaps` is seen, and each of the others holds the step that the next was gone into by.
@Serializable
data class OpenPages(
    val roadmaps: List<String> = emptyList(),
    val group: BoardGroup? = null,
    val order: BoardOrder = BoardOrder.Nearest,
    val finding: Finding? = null,
    val choice: Choice? = null,
    val revealed: String? = null,
    // The pages of steps over the last roadmap, each opened from the one before it.
    val trail: List<String> = emptyList(),
    val isHistoryOpen: Boolean = false,
    val details: OpenDetails? = null,
    val step: StepDraft? = null,
    val pasted: PastedText? = null,
    val isListOpen: Boolean = false,
    val listWords: String = "",
    val roadmap: RoadmapDraft? = null,
) {
    // Android ends an app that asks it to keep too much. A long text stays with the work alone, which outlives a turn.
    fun withoutLongTexts() = copy(
        pasted = pasted?.run { if (text.length > LONGEST_KEPT) copy(text = HELD_BY_WORK) else this },
        roadmap = roadmap?.run { if ((planText?.length ?: 0) > LONGEST_KEPT) copy(planText = HELD_BY_WORK) else this },
    )
}

@Stable
class RoadmapPages(kept: OpenPages = OpenPages()) {
    var open by mutableStateOf(kept)
        private set

    val query: BoardQuery
        get() = BoardQuery(
            order = open.order,
            kinds = setOfNotNull(open.finding?.kind),
            words = open.finding?.words.orEmpty().trim(),
            isDoneUnfolded = open.group == BoardGroup.Done || open.choice != null || open.finding != null,
            revealed = open.revealed,
        )

    // Another roadmap in the place of what was open. The order of the steps lasts as long as the visit.
    fun show(roadmap: String) {
        open = OpenPages(listOf(roadmap), order = open.order)
    }

    // Holds on to the roadmap that is shown without having been chosen, so that no other takes its place meanwhile.
    fun stay(roadmap: String) {
        if (open.roadmaps.isEmpty()) open = open.copy(roadmaps = listOf(roadmap))
    }

    fun goInto(roadmap: String) {
        open = OpenPages(open.roadmaps + roadmap, order = open.order)
    }

    fun goOut() {
        open = OpenPages(open.roadmaps.dropLast(1), order = open.order)
    }

    // One that is not there any more is not gone back to either.
    fun forget(roadmap: String) {
        if (roadmap !in open.roadmaps) return

        val left = open.roadmaps.takeWhile { it != roadmap }
        open = OpenPages(left, order = open.order, isListOpen = open.isListOpen, listWords = open.listWords, roadmap = open.roadmap)
    }

    fun openGroup(group: BoardGroup) {
        open = open.copy(group = group)
    }

    fun closeGroup() {
        open = open.copy(group = null)
    }

    fun find(finding: Finding) {
        open = open.copy(finding = finding, group = null, choice = null)
    }

    fun closeFinding() {
        open = open.copy(finding = null)
    }

    // Beginning with a step that a finger was held on, or with none.
    fun choose(step: String? = null) {
        open = open.copy(choice = Choice(setOfNotNull(step)), group = null)
    }

    fun choose(choice: Choice) {
        if (open.choice != null) open = open.copy(choice = choice)
    }

    fun closeChoice() {
        open = open.copy(choice = null)
    }

    // One that lies beneath already is gone back to.
    fun visit(step: String) {
        open = open.copy(trail = open.trail.takeWhile { it != step } + step, isHistoryOpen = false, details = null)
    }

    fun leaveStep() {
        open = open.copy(trail = open.trail.dropLast(1), isHistoryOpen = false, details = null)
    }

    // One that is not there any more has no page.
    fun forgetStep(step: String) {
        open = open.copy(
            trail = open.trail - step,
            isHistoryOpen = open.isHistoryOpen && open.trail.lastOrNull() != step,
            details = open.details?.takeIf { it.step != step },
        )
    }

    fun openHistory() {
        open = open.copy(isHistoryOpen = true)
    }

    fun closeHistory() {
        open = open.copy(isHistoryOpen = false)
    }

    fun openDetails(step: String) {
        open = open.copy(details = OpenDetails(step))
    }

    fun openList(list: StepList) {
        open = open.copy(details = open.details?.copy(list = list))
    }

    fun closeStepList() {
        open = open.copy(details = open.details?.copy(list = null))
    }

    fun closeDetails() {
        open = open.copy(details = null)
    }

    fun startStep(draft: StepDraft) {
        open = open.copy(step = draft)
    }

    fun change(draft: StepDraft) {
        if (open.step != null) open = open.copy(step = draft)
    }

    fun closeStep() {
        open = open.copy(step = null)
    }

    fun paste(text: PastedText) {
        open = open.copy(pasted = text)
    }

    fun closePasted() {
        open = open.copy(pasted = null)
    }

    // A step that has just been made is shown on the Board, wherever it was made from.
    fun reveal(step: String) {
        open = open.copy(revealed = step, group = null, step = null, pasted = null)
    }

    fun openList() {
        open = open.copy(isListOpen = true, listWords = "")
    }

    fun findInList(words: String) {
        open = open.copy(listWords = words)
    }

    fun closeList() {
        open = open.copy(isListOpen = false, listWords = "")
    }

    fun startRoadmap(draft: RoadmapDraft) {
        open = open.copy(roadmap = draft)
    }

    fun change(draft: RoadmapDraft) {
        if (open.roadmap != null) open = open.copy(roadmap = draft)
    }

    fun closeRoadmap() {
        open = open.copy(roadmap = null)
    }

    companion object {
        // What an older version of the app has kept may have another shape. Then nothing is kept.
        val Saver = Saver<RoadmapPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenPages.serializer(), pages.open.withoutLongTexts()) },
            restore = { kept ->
                try {
                    RoadmapPages(decodeFromSavedState(OpenPages.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
