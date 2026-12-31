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
import works.windmill.coach.FieldKey
import works.windmill.coach.OpenTalk
import works.windmill.coach.Purpose
import works.windmill.roadmap.coach.OpenCoach
import works.windmill.roadmap.folders.FolderNaming
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.HELD_BY_WORK
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.KindKey
import works.windmill.roadmap.kept.LeftViews
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.listing
import works.windmill.roadmap.lists.RoadmapDraft
import works.windmill.roadmap.steps.PastedText
import works.windmill.roadmap.steps.StepDraft

private const val LONGEST_KEPT = 20_000

// The groups that have a page of their own over the Board.
enum class BoardGroup { Locked, Done }

@Serializable
data class Finding(val words: String = "", val kind: Hue? = null) {
    val looksForNothing get() = words.isBlank() && kind == null
}

// A step's Details, and the list of its that stands over them, or the list alone where its page leads there itself.
@Serializable
data class OpenDetails(val step: String, val list: StepList? = null, val isListAlone: Boolean = false)

enum class StepList { Requires, Opens, Links, Roadmap }

// A roadmap's Details, and the page of theirs that stands over them. The kinds can be opened from a step's Details too.
@Serializable
data class OpenAbout(
    val page: AboutPage? = null,
    val kind: KindKey? = null,
    // The kind was made a moment ago, and waits for its name.
    val isKindNew: Boolean = false,
    // The guide as it is written, until it is saved or let go.
    val guide: Typed? = null,
)

enum class AboutPage { Guide, Kinds, Activity }

// All roadmaps: the words that one is looked for by, the folder whose page stands over them, the guide of one, the roadmap
// that a folder is chosen for, and a folder's name while it is typed. A folder is held as it was last seen.
@Serializable
data class OpenList(
    val words: String = "",
    val folder: Folder? = null,
    val guide: OpenGuide? = null,
    val moving: String? = null,
    val naming: FolderNaming? = null,
) {
    fun following(roadmaps: Roadmaps) = copy(
        folder = folder?.let(roadmaps::standing),
        guide = guide?.following(roadmaps),
        moving = moving?.takeIf { roadmaps.listing(it) != null },
        naming = naming?.following(roadmaps),
    )
}

// A folder's guide, and what is written over it until that is saved or let go.
@Serializable
data class OpenGuide(val folder: Folder, val draft: Typed? = null, val isGone: Boolean = false) {
    // Once the folder is deleted elsewhere it stays only for words that would be lost with it.
    fun following(roadmaps: Roadmaps): OpenGuide? {
        val standing = roadmaps.standing(folder) ?: return copy(isGone = true).takeIf { draft?.isChange == true }

        return copy(folder = standing, isGone = false)
    }

    val withoutDraft get() = copy(draft = null).takeIf { !isGone }
}

// What a person has open of one roadmap, and all that was typed there. Beneath it lies the roadmap that one of whose steps
// led here, just as it was left. Android keeps it for an app it has ended, by these names.
@Serializable
data class OpenPages(
    // None until a person has chosen one, or done something with the one that is shown.
    val shown: String? = null,
    val beneath: OpenPages? = null,
    val group: BoardGroup? = null,
    val order: BoardOrder = BoardOrder.Nearest,
    val isGraph: Boolean = false,
    // Where each Graph was left, by its roadmap. One that was left whole is not here.
    val cameras: Map<String, Camera> = emptyMap(),
    // The step that is selected on the Graph, and one that is still to be brought into its middle.
    val selected: String? = null,
    val sought: String? = null,
    val finding: Finding? = null,
    val choice: Choice? = null,
    val revealed: String? = null,
    // The pages of steps over the roadmap, each opened from the one before it.
    val trail: List<String> = emptyList(),
    val coach: OpenCoach? = null,
    // The conversation that was in sight last about each thing one asks about, where one goes on.
    val chats: Map<FieldKey, String> = emptyMap(),
    val isHistoryOpen: Boolean = false,
    val details: OpenDetails? = null,
    val step: StepDraft? = null,
    val pasted: PastedText? = null,
    val list: OpenList? = null,
    val isSetAsideOpen: Boolean = false,
    val roadmap: RoadmapDraft? = null,
    val about: OpenAbout? = null,
    // The guide that was being written of a roadmap that has gone elsewhere since, until its words are let go.
    val lostGuide: Typed? = null,
) {
    // From the outermost roadmap to the one that is seen.
    val way: List<OpenPages> get() = generateSequence(this, OpenPages::beneath).toList().reversed()

    // The kinds can be opened from a step too, and then no Details of the roadmap lie beneath them.
    val areDetailsOpen get() = about != null && details == null && step == null

    // The steps whose pages lie over Coach, or over the roadmap where Coach is not open.
    val stepsOnTop: List<String> get() = trail.drop(coach?.over ?: 0)

    val isChatInSight get() = coach?.isUnderPage == false && stepsOnTop.isEmpty()

    // A roadmap that leads here is not gone into again, since Back goes there.
    fun leadsHere(roadmap: String) = way.any { it.shown == roadmap }

    val query: BoardQuery
        get() = BoardQuery(
            order = order,
            kinds = setOfNotNull(finding?.kind),
            words = finding?.words.orEmpty().trim(),
            isDoneUnfolded = group == BoardGroup.Done || choice != null || finding != null,
            revealed = revealed,
        )

    // Another roadmap, with its steps in the same order. That lasts as long as the visit.
    fun visiting(roadmap: String?, beneath: OpenPages?, isGraph: Boolean = false) =
        OpenPages(roadmap, beneath, order = order, isGraph = isGraph, cameras = cameras, chats = chats)

    // The one beneath as it was left, but for what all of them share.
    fun left(): OpenPages = beneath?.copy(order = order, cameras = cameras, chats = chats) ?: visiting(roadmap = null, beneath = null)

    // Without one that is not there any more. What stands over all of them stays, and so does what it led to.
    fun without(roadmap: String): OpenPages {
        if (shown == roadmap) {
            val lost = about?.guide?.takeIf(Typed::isChange) ?: lostGuide
            return left().copy(list = list, isSetAsideOpen = isSetAsideOpen, roadmap = this.roadmap, lostGuide = lost)
        }

        val under = beneath ?: return this
        return copy(beneath = if (under.shown == roadmap) under.beneath else under.without(roadmap))
    }

    // Android ends an app that asks it to keep too much. A long text stays with the work alone, which outlives a turn.
    fun withoutLongTexts() = copy(
        pasted = pasted?.run { if (text.length > LONGEST_KEPT) copy(text = HELD_BY_WORK) else this },
        roadmap = roadmap?.run { if ((planText?.length ?: 0) > LONGEST_KEPT) copy(planText = HELD_BY_WORK) else this },
    )
}

// `views` answers with the person's own, and with none for somebody else's roadmap or while there is no roadmap at all.
@Stable
class RoadmapPages(kept: OpenPages = OpenPages(), private val views: () -> LeftViews? = { null }) {
    var open by mutableStateOf(kept)
        private set

    // What is open of one of the roadmaps on the way here.
    fun at(roadmap: String): OpenPages? = open.way.find { it.shown == roadmap || it.shown == null }

    // Another roadmap in the place of what was open.
    fun show(roadmap: String) {
        open = open.visiting(roadmap, beneath = null, isGraph = isLeftOnGraph(roadmap))
    }

    // Holds on to the roadmap that is shown without having been chosen, so that no other takes its place meanwhile.
    fun stay(roadmap: String) {
        if (open.shown == null) open = open.copy(shown = roadmap, isGraph = isLeftOnGraph(roadmap))
    }

    fun goInto(roadmap: String) {
        open = open.visiting(roadmap, beneath = open, isGraph = isLeftOnGraph(roadmap))
    }

    private fun isLeftOnGraph(roadmap: String) = views()?.isGraph(roadmap) == true

    // To the Graph of the roadmap that is seen, or to its Board.
    private fun turn(turned: OpenPages) {
        open = turned
        turned.shown?.let { views()?.leave(it, turned.isGraph) }
    }

    fun goOut() {
        open = open.left()
    }

    // Out to one of those that lead here.
    fun goOutTo(roadmap: String) {
        if (!open.leadsHere(roadmap)) return

        while (open.shown != roadmap) goOut()
    }

    // One that is not there any more is not gone back to either.
    fun forget(roadmap: String) {
        open = open.without(roadmap)
        views()?.leave(roadmap, isGraph = false)
    }

    // With a step it opens on that one, over whose page it may have been asked for.
    fun showGraph(step: String? = null) {
        val graph = open.copy(
            isGraph = true,
            group = null,
            finding = null,
            choice = null,
            trail = emptyList(),
            coach = null,
            selected = step ?: open.selected,
            sought = step,
        )
        turn(graph)
    }

    fun showBoard() = turn(open.copy(isGraph = false, sought = null))

    fun select(step: String?) {
        open = open.copy(selected = step)
    }

    // The Graph has it in its middle.
    fun found() {
        open = open.copy(sought = null)
    }

    fun leaveAt(roadmap: String, camera: Camera?) {
        val others = open.cameras - roadmap
        open = open.copy(cameras = if (camera == null) others else others + (roadmap to camera))
    }

    fun openGroup(group: BoardGroup) {
        open = open.copy(group = group)
    }

    fun closeGroup() {
        open = open.copy(group = null)
    }

    // The Board is where steps are looked for and chosen.
    fun find(finding: Finding) = turn(open.copy(finding = finding, group = null, choice = null, isGraph = false))

    fun closeFinding() {
        open = open.copy(finding = null)
    }

    // Beginning with a step that a finger was held on, or with none.
    fun choose(step: String? = null) = turn(open.copy(choice = Choice(setOfNotNull(step)), group = null, isGraph = false))

    fun choose(choice: Choice) {
        if (open.choice != null) open = open.copy(choice = choice)
    }

    fun closeChoice() {
        open = open.copy(choice = null)
    }

    // One that lies beneath already is gone back to, and Coach goes with what lay over it.
    fun visit(step: String) {
        val trail = open.trail.takeWhile { it != step } + step
        open = open.copy(trail = trail, coach = open.coach?.takeIf { it.over < trail.size }, isHistoryOpen = false, details = null)
    }

    fun leaveStep() {
        open = open.copy(trail = open.trail.dropLast(1), isHistoryOpen = false, details = null)
    }

    // One that is not there any more has no page.
    fun forgetStep(step: String) {
        val isBeneathCoach = open.trail.indexOf(step) in 0..<(open.coach?.over ?: 0)
        open = open.copy(
            trail = open.trail - step,
            coach = if (isBeneathCoach) open.coach?.run { copy(over = over - 1) } else open.coach,
            isHistoryOpen = open.isHistoryOpen && open.trail.lastOrNull() != step,
            details = open.details?.takeIf { it.step != step },
        )
    }

    // To write on in what was said last about it, or in a new chat.
    fun askCoach(about: FieldKey) = show(OpenCoach(about, OpenTalk(open.chats[about], purpose = Purpose.Write), over = open.trail.size))

    // To read it. Where nobody says what it is about, that comes to light as it is read.
    fun openChat(about: FieldKey?, conversation: String?) {
        show(OpenCoach(about ?: known(conversation), OpenTalk(conversation, purpose = Purpose.Read), over = open.trail.size))
    }

    fun turnChat(change: OpenTalk.() -> OpenTalk) {
        open.coach?.let { show(it.copy(talk = it.talk.change())) }
    }

    // Another one in the place of the one in sight. A new chat is about the same as that.
    fun showChat(conversation: String?) {
        val coach = open.coach ?: return
        val about = when (conversation) {
            null -> coach.about ?: FieldKey(open.shown)
            coach.talk.conversation -> coach.about
            else -> known(conversation)
        }
        show(OpenCoach(about, OpenTalk.opened(conversation), coach.over))
    }

    fun knowAbout(conversation: String, about: FieldKey) {
        open.coach?.takeIf { it.about == null && it.talk.conversation == conversation }?.let { show(it.copy(about = about)) }
    }

    // The question of a new chat has begun a conversation. It is found there again by whoever has gone elsewhere since.
    fun begun(about: FieldKey, conversation: String) {
        val coach = open.coach
        when {
            coach?.about == about && coach.talk.conversation == null -> show(coach.copy(talk = coach.talk.begun(conversation)))
            about !in open.chats -> open = open.copy(chats = open.chats + (about to conversation))
        }
    }

    fun narrowHistory(only: String?) {
        open = open.copy(coach = open.coach?.copy(only = only))
    }

    fun openReview(proposal: String) {
        open = open.copy(coach = open.coach?.copy(review = proposal))
    }

    // One page of Coach's at a time, from the top.
    fun leaveChat() {
        val coach = open.coach ?: return
        when {
            coach.review != null -> open = open.copy(coach = coach.copy(review = null))
            coach.talk.isUnderPage -> show(coach.copy(talk = coach.talk.back()))
            else -> open = open.copy(coach = null)
        }
    }

    private fun known(conversation: String?) = open.chats.entries.find { it.value == conversation }?.key

    private fun show(coach: OpenCoach) {
        val about = coach.about
        val conversation = coach.talk.conversation
        val chats = when {
            about == null -> open.chats
            conversation == null -> open.chats - about
            else -> open.chats + (about to conversation)
        }
        open = open.copy(coach = coach, chats = chats)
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

    // From the step's own page, which is gone back to.
    fun openListAlone(step: String, list: StepList) {
        open = open.copy(details = OpenDetails(step, list, isListAlone = true))
    }

    fun closeStepList() {
        open = open.copy(details = open.details?.takeIf { !it.isListAlone }?.copy(list = null))
    }

    fun closeDetails() {
        open = open.copy(details = null)
    }

    // The order lasts as long as the visit.
    fun arrange(order: BoardOrder) {
        open = open.copy(order = order)
    }

    fun openAbout() {
        open = open.copy(about = OpenAbout())
    }

    fun openAbout(page: AboutPage) {
        open = open.copy(about = OpenAbout(page))
    }

    // Back to the Details it was opened from, which may be a step's, or to a step that is still to be made.
    fun closeAboutPage() {
        open = open.copy(about = OpenAbout().takeIf { open.about?.page != null && open.areDetailsOpen })
    }

    fun closeAbout() {
        open = open.copy(about = null)
    }

    fun openKind(kind: KindKey, isNew: Boolean = false) {
        open = open.copy(about = OpenAbout(AboutPage.Kinds, kind, isNew))
    }

    fun closeKind() {
        open = open.copy(about = OpenAbout(AboutPage.Kinds))
    }

    fun writeGuide(words: Typed) {
        if (open.about?.page == AboutPage.Guide) open = open.copy(about = OpenAbout(AboutPage.Guide, guide = words))
    }

    fun closeGuideDraft() {
        if (open.about?.page == AboutPage.Guide) openAbout(AboutPage.Guide)
    }

    fun writeLostGuide(words: Typed) {
        if (open.lostGuide != null) open = open.copy(lostGuide = words)
    }

    fun closeLostGuide() {
        open = open.copy(lostGuide = null)
    }

    fun startStep(draft: StepDraft) {
        open = open.copy(step = draft)
    }

    fun change(draft: StepDraft) {
        if (open.step != null) open = open.copy(step = draft)
    }

    fun openPlace(list: StepList) {
        open = open.copy(step = open.step?.copy(list = list))
    }

    fun closePlace() {
        open = open.copy(step = open.step?.copy(list = null))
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

    // A step that has just been made is shown on the Board or the Graph, wherever it was made from.
    fun reveal(step: String) {
        open = open.copy(revealed = step, group = null, step = null, pasted = null)
        if (open.isGraph) open = open.copy(selected = step, sought = step)
    }

    fun openList() {
        open = open.copy(list = OpenList())
    }

    fun findInList(words: String) {
        open = open.copy(list = open.list?.copy(words = words))
    }

    fun closeList() {
        open = open.copy(list = null)
    }

    fun openFolder(folder: Folder) {
        open = open.copy(list = open.list?.copy(folder = folder))
    }

    fun closeFolder() {
        open = open.copy(list = open.list?.copy(folder = null))
    }

    fun openGuide(folder: Folder) {
        open = open.copy(list = open.list?.copy(guide = OpenGuide(folder)))
    }

    fun writeFolderGuide(words: Typed) {
        open.list?.guide?.let { guide -> open = open.copy(list = open.list?.copy(guide = guide.copy(draft = words))) }
    }

    fun closeFolderGuideDraft() {
        open = open.copy(list = open.list?.run { copy(guide = guide?.withoutDraft) })
    }

    fun closeFolderGuide() {
        open = open.copy(list = open.list?.copy(guide = null))
    }

    fun move(roadmap: String) {
        open = open.copy(list = open.list?.copy(moving = roadmap))
    }

    fun closeMoving() {
        open = open.copy(list = open.list?.copy(moving = null))
    }

    fun nameFolder(naming: FolderNaming) {
        open = open.copy(list = open.list?.copy(naming = naming))
    }

    fun typeFolderName(words: String) {
        open.list?.naming?.let { nameFolder(it.with(words)) }
    }

    fun closeFolderNaming() {
        open = open.copy(list = open.list?.copy(naming = null))
    }

    // The folders that something is open of, as they stand now. A roadmap for one that is deleted is made in none.
    fun follow(roadmaps: Roadmaps) {
        val draft = open.roadmap
        open = open.copy(
            list = open.list?.following(roadmaps),
            roadmap = draft?.copy(folder = draft.folder?.let(roadmaps::standing)),
        )
    }

    fun openSetAside() {
        open = open.copy(isSetAsideOpen = true)
    }

    fun closeSetAside() {
        open = open.copy(isSetAsideOpen = false)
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
        fun saver(views: () -> LeftViews? = { null }) = Saver<RoadmapPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenPages.serializer(), pages.open.withoutLongTexts()) },
            restore = { kept ->
                try {
                    RoadmapPages(decodeFromSavedState(OpenPages.serializer(), kept), views)
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
