package works.windmill.roadmap

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.PartsInSight
import works.windmill.coach.field.rememberPhotoSources
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.rememberTouch
import works.windmill.design.bars.TopBar
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.over.rememberCopy
import works.windmill.design.pages.PageStack
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.roadmap.activity.RoadmapActivity
import works.windmill.roadmap.activity.StepHistory
import works.windmill.roadmap.aside.SetAsidePage
import works.windmill.roadmap.board.BoardFrame
import works.windmill.roadmap.board.BoardPage
import works.windmill.roadmap.board.BoardReading
import works.windmill.roadmap.board.Following
import works.windmill.roadmap.board.GroupPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.board.OnItsWay
import works.windmill.roadmap.coach.ChatHistory
import works.windmill.roadmap.coach.ChatPage
import works.windmill.roadmap.coach.ChatPhoto
import works.windmill.roadmap.coach.ChatPlace
import works.windmill.roadmap.coach.ChatReview
import works.windmill.roadmap.coach.OpenCoach
import works.windmill.roadmap.coach.OverChats
import works.windmill.roadmap.deleting.DeletionQuestion
import works.windmill.roadmap.details.KindPage
import works.windmill.roadmap.details.KindsPage
import works.windmill.roadmap.details.RoadmapDetails
import works.windmill.roadmap.folders.FolderNameDialog
import works.windmill.roadmap.folders.FolderPage
import works.windmill.roadmap.folders.FoldersInSight
import works.windmill.roadmap.folders.MoveSheet
import works.windmill.roadmap.guides.FolderGuide
import works.windmill.roadmap.guides.GuidePage
import works.windmill.roadmap.guides.LostGuide
import works.windmill.roadmap.guides.RoadmapGuide
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapStore
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.asideCount
import works.windmill.roadmap.lists.NewRoadmapPage
import works.windmill.roadmap.lists.RoadmapDraft
import works.windmill.roadmap.lists.RoadmapListPage
import works.windmill.roadmap.lists.copiedText
import works.windmill.roadmap.sharing.ShareSheet
import works.windmill.roadmap.steps.DraftedStep
import works.windmill.roadmap.steps.KeptForm
import works.windmill.roadmap.steps.NewStepSheet
import works.windmill.roadmap.steps.PasteStepsSheet
import works.windmill.roadmap.steps.PastedText
import works.windmill.roadmap.steps.StandingStep
import works.windmill.roadmap.steps.StepDetails
import works.windmill.roadmap.steps.StepListPage
import works.windmill.roadmap.steps.StepScreen

// The pages of the room, one on another. A roadmap that a step opens lies on the one it was opened from.
private sealed interface RoomPlace {
    data object NoRoadmap : RoomPlace

    data class Board(val roadmap: String, val depth: Int) : RoomPlace

    data class Group(val roadmap: String, val group: BoardGroup) : RoomPlace

    data class Step(val roadmap: String, val step: String) : RoomPlace

    data class Coach(val roadmap: String) : RoomPlace

    data class CoachHistory(val roadmap: String) : RoomPlace

    data class CoachPhoto(val roadmap: String) : RoomPlace

    data class CoachReview(val roadmap: String) : RoomPlace

    data class History(val roadmap: String, val step: String) : RoomPlace

    data class Beside(val roadmap: String, val step: String, val list: StepList) : RoomPlace

    // The same list of a step that is still to be made.
    data class Placing(val list: StepList) : RoomPlace

    data object Details : RoomPlace

    data object Guide : RoomPlace

    data object Kinds : RoomPlace

    data object Kind : RoomPlace

    data object Activity : RoomPlace

    data object AllRoadmaps : RoomPlace

    data object Folder : RoomPlace

    data object GuideOfFolder : RoomPlace

    data object SetAside : RoomPlace

    data object NewRoadmap : RoomPlace
}

// The Board of the roadmap that is open, and all that is done from it. Until there are roadmaps to show, the room's bar over
// a page that loads.
@Composable
fun RoadmapRoom(menu: @Composable () -> Unit, roadmap: Roadmap? = null, start: OpenPages = OpenPages()) {
    // Held above every page, since a page that is replaced takes along what it holds.
    val views by rememberUpdatedState(roadmap?.work?.store?.views)
    val pages = rememberSaveable(saver = RoadmapPages.saver { views }) { RoadmapPages(start) { views } }

    if (roadmap == null) {
        Scaffold(topBar = { TopBar(lead = menu) }) { inside -> LoadingPage(Modifier.padding(inside)) }
        return
    }

    val work = roadmap.work
    val open = pages.open
    val stack = open.way.mapNotNull { of -> (of.shown ?: roadmap.roadmaps.first)?.let { it to of } }.toMap()

    val snacks = remember { SnackbarHostState() }
    val snackbar = @Composable { SnackbarPlace(snacks) }
    val chats = roadmap.coach?.let {
        ChatPlace(it, pages, roadmap.roadmaps, rememberPhotoSources(it.work::toQuestion), remember { PartsInSight() }, snacks, snackbar)
    }
    val readings = readings(stack, roadmap, pages, chats)

    val opened = { id: String -> (readings[id]?.opening as? Opening.Read)?.roadmap }
    val shown = stack.keys.lastOrNull()?.let(opened)

    val about = about(shown.takeIf { open.about != null })

    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val copy = rememberCopy(snacks)

    val noText = stringResource(R.string.no_text_to_paste)
    val tell = rememberTelling(snacks)
    val nameRoadmap = { folder: Folder? ->
        scope.launch { work.begun(RoadmapStore::newRoadmapId)?.let { pages.startRoadmap(RoadmapDraft(it, folder)) } }
        Unit
    }

    AnswersOf(work, pages, tell)
    DeletionQuestion(work)
    FoldersInSight(roadmap.roadmaps, work, pages, tell)
    MoveSheet(roadmap.roadmaps, work, pages)
    ShareSheet(shown, roadmap, copy)
    open.list?.naming?.let { FolderNameDialog(it, work, pages) }
    chats?.let { OverChats(open.coach, it) }

    val frame = BoardFrame(
        menu,
        snackbar,
        above = { id ->
            stack.keys.takeWhile { it != id }.map { above -> Listing(above, opened(above)?.title, opened(above)?.counts) }
        },
        onList = pages::openList,
        onSetAside = pages::openSetAside,
        onPaste = { into ->
            scope.launch {
                val text = copiedText(context, clipboard)
                val plan = text?.let { work.read(it, into) }
                if (text == null || plan == null) tell(noText) else pages.paste(PastedText(into, text))
            }
        },
    )

    PageStack(
        pages = buildList {
            if (stack.isEmpty()) add(RoomPlace.NoRoadmap)
            stack.entries.forEachIndexed { depth, (id, of) ->
                add(RoomPlace.Board(id, depth))
                of.group?.let { add(RoomPlace.Group(id, it)) }
                val beneath = of.trail.dropLast(of.stepsOnTop.size)
                for (step in beneath) add(RoomPlace.Step(id, step))
                of.coach?.takeIf { chats != null }?.let { coach ->
                    add(RoomPlace.Coach(id))
                    if (coach.talk.isHistory) add(RoomPlace.CoachHistory(id))
                    if (coach.talk.photo != null) add(RoomPlace.CoachPhoto(id))
                    if (coach.review != null) add(RoomPlace.CoachReview(id))
                }
                for (step in of.stepsOnTop) add(RoomPlace.Step(id, step))
                if (of.isHistoryOpen) add(RoomPlace.History(id, of.trail.last()))
                of.details?.run { list?.let { add(RoomPlace.Beside(id, step, it)) } }
            }
            open.step?.list?.let { add(RoomPlace.Placing(it)) }
            if (open.areDetailsOpen) add(RoomPlace.Details)
            if (open.about?.page == AboutPage.Guide || open.lostGuide != null) add(RoomPlace.Guide)
            if (open.about?.page == AboutPage.Kinds) add(RoomPlace.Kinds)
            if (open.about?.kind != null) add(RoomPlace.Kind)
            if (open.about?.page == AboutPage.Activity) add(RoomPlace.Activity)
            if (open.list != null) add(RoomPlace.AllRoadmaps)
            if (open.list?.folder != null) add(RoomPlace.Folder)
            if (open.list?.guide != null) add(RoomPlace.GuideOfFolder)
            if (open.isSetAsideOpen) add(RoomPlace.SetAside)
            if (open.roadmap != null) add(RoomPlace.NewRoadmap)
        },
        onBack = {
            when {
                open.roadmap != null -> pages.closeRoadmap()
                open.isSetAsideOpen -> pages.closeSetAside()
                open.list?.guide != null -> pages.closeFolderGuide()
                open.list?.folder != null -> pages.closeFolder()
                open.list != null -> pages.closeList()
                open.about?.kind != null -> pages.closeKind()
                open.about != null -> pages.closeAboutPage()
                open.step?.list != null -> pages.closePlace()
                open.details?.list != null -> pages.closeStepList()
                open.isHistoryOpen -> pages.closeHistory()
                open.stepsOnTop.isNotEmpty() -> pages.leaveStep()
                open.coach != null -> pages.leaveChat()
                open.group != null -> pages.closeGroup()
                else -> pages.goOut()
            }
        },
    ) { place ->
        when (place) {
            RoomPlace.NoRoadmap -> {
                ListInSight(roadmap)
                NoRoadmap(menu, roadmap.roadmaps, pages, onNew = { nameRoadmap(null) }, snackbar)
            }

            is RoomPlace.Board -> {
                val reading = remember { readings.getOrPut(place.roadmap, ::BoardReading) }
                BoardPage(place.roadmap, place.depth, reading, roadmap, pages, frame)
            }

            is RoomPlace.Group -> {
                val reading = remember { readings.getOrPut(place.roadmap, ::BoardReading) }
                GroupPage(place.group, reading, roadmap, pages, snackbar)
            }

            is RoomPlace.Step -> whileOpen(opened(place.roadmap))?.let {
                val landings = remember { readings.getOrPut(place.roadmap, ::BoardReading).landings }
                StepScreen(place.step, it, landings, roadmap, pages, copy, snackbar)
            }

            is RoomPlace.Coach -> InChat(place.roadmap, pages, chats) { chat, of ->
                val reading = remember { readings.getOrPut(place.roadmap, ::BoardReading) }
                ChatPage(place.roadmap, chat, reading.chat, of)
            }

            is RoomPlace.CoachHistory -> InChat(place.roadmap, pages, chats) { chat, of ->
                ListInSight(roadmap)
                ChatHistory(place.roadmap, chat, of)
            }

            is RoomPlace.CoachPhoto -> InChat(place.roadmap, pages, chats) { chat, of -> ChatPhoto(chat, of) }

            is RoomPlace.CoachReview -> InChat(place.roadmap, pages, chats) { chat, of ->
                ListInSight(roadmap)
                ChatReview(chat, of)
            }

            is RoomPlace.History -> whileOpen(opened(place.roadmap))?.let { StepHistory(place.step, it, roadmap.clock, pages::closeHistory) }

            is RoomPlace.Beside -> whileOpen(opened(place.roadmap))?.let { opened ->
                if (place.list == StepList.Roadmap) ListInSight(roadmap)

                val step = StandingStep(place.step, opened.id, work)
                StepListPage(place.list, step, opened, roadmap, pages::closeStepList, snackbar)
            }

            is RoomPlace.Placing -> whileOpen(open.step)?.let { draft ->
                whileOpen(opened(draft.step.roadmap))?.let { opened ->
                    if (place.list == StepList.Roadmap) ListInSight(roadmap)

                    val step = DraftedStep(draft.step, pages)
                    StepListPage(place.list, step, opened, roadmap, pages::closePlace, snackbar)
                }
            }

            RoomPlace.Details -> AboutOpen(shown, about) { opened, now ->
                RoadmapDetails(opened, now, work, pages, onPaste = { frame.onPaste(opened.id) }, snackbar)
            }

            // One page for both, so that a person goes on writing where they were.
            RoomPlace.Guide -> {
                val lost = open.lostGuide?.let { LostGuide(it, pages) }
                val standing = if (shown != null && about != null) RoadmapGuide(shown, about, work, pages, roadmap.sharing.isSignedIn) else null

                whileOpen(lost ?: standing)?.let { GuidePage(it, work.store.limits.guide, copy, snackbar) }
            }

            RoomPlace.Kinds -> AboutOpen(shown, about) { opened, now -> KindsPage(opened, now, work, pages, snackbar) }

            RoomPlace.Kind -> AboutOpen(shown, about) { opened, now ->
                whileOpen(open.about?.kind?.let(now::kind))?.let { KindPage(it, opened, now, work, pages, snackbar) }
            }

            RoomPlace.Activity -> whileOpen(shown)?.let {
                val openStep = { step: String ->
                    pages.closeAbout()
                    pages.visit(step)
                }
                RoadmapActivity(it, roadmap.clock, openStep, pages::closeAboutPage)
            }

            RoomPlace.AllRoadmaps -> {
                ListInSight(roadmap)
                RoadmapListPage(roadmap.roadmaps, stack.keys.firstOrNull(), work, pages, onNew = { nameRoadmap(null) }, snackbar)
            }

            RoomPlace.Folder -> {
                ListInSight(roadmap)
                val seen = open.list?.folder
                FolderPage(seen, roadmap.roadmaps, stack.keys.firstOrNull(), work, pages, onNew = { nameRoadmap(seen) }, snackbar)
            }

            RoomPlace.GuideOfFolder -> whileOpen(open.list?.guide)?.let { seen ->
                ListInSight(roadmap)
                val stands = whileOpen(remember(roadmap.roadmaps, seen.folder) { roadmap.roadmaps.guide(seen.folder) })
                GuidePage(FolderGuide(seen, stands, work, pages), work.store.limits.guide, copy, snackbar)
            }

            RoomPlace.SetAside -> {
                ListInSight(roadmap)
                SetAsidePage(roadmap.roadmaps, work, copy, pages::closeSetAside, snackbar)
            }

            RoomPlace.NewRoadmap -> whileOpen(open.roadmap)?.let { draft ->
                // The folder it is for may be deleted meanwhile.
                if (draft.folder != null) ListInSight(roadmap)
                NewRoadmapPage(draft, work, onChange = pages::change, onClose = pages::closeRoadmap, onNoText = { tell(noText) }, snackbar)
            }
        }
    }

    if (shown != null) StepSheets(shown, work, pages)
}

// What the open roadmap says of itself, once it is asked for, and again after each change.
@Composable
private fun about(asked: OpenRoadmap?): RoadmapAbout? {
    var about by retain(asked?.id) { mutableStateOf<RoadmapAbout?>(null) }
    LaunchedEffect(asked) { about = asked?.about() }

    return about
}

@Composable
private fun InChat(roadmap: String, pages: RoadmapPages, place: ChatPlace?, page: @Composable (OpenCoach, ChatPlace) -> Unit) {
    val open = whileOpen(pages.at(roadmap)?.coach) ?: return
    val chats = whileOpen(place) ?: return

    page(open, chats)
}

@Composable
private fun AboutOpen(shown: OpenRoadmap?, about: RoadmapAbout?, page: @Composable (OpenRoadmap, RoadmapAbout) -> Unit) {
    val opened = whileOpen(shown) ?: return
    val now = whileOpen(about) ?: return

    page(opened, now)
}

// Reads each roadmap on the way here, so that the one beneath is there when Back shows it, as it was left.
@Composable
private fun readings(
    stack: Map<String, OpenPages>,
    roadmap: Roadmap,
    pages: RoadmapPages,
    chats: ChatPlace?,
): MutableMap<String, BoardReading> {
    val readings = retain { mutableMapOf<String, BoardReading>() }

    LaunchedEffect(stack.keys) {
        stack.keys.firstOrNull()?.let(pages::stay)
        readings.keys.retainAll(stack.keys)
    }

    for ((id, of) in stack) {
        key(id) {
            val reading = readings.getOrPut(id, ::BoardReading)
            reading.Following(roadmap.roadmaps, id, of.query, of.isGraph)
            LaunchedEffect(reading.opening) {
                if (reading.opening != Opening.Gone) return@LaunchedEffect

                val form = pages.at(id)?.step
                val last = reading.last
                if (form != null && last != null) roadmap.work.keep(form.halfMade, last)
                pages.forget(id)
            }

            val form = of.step
            val last = reading.last
            if (form != null && last != null) KeptForm(form.halfMade, last, roadmap.work)

            val coach = of.coach
            if (coach != null && chats != null) {
                val opened = (reading.opening as? Opening.Read)?.roadmap
                reading.chat.Following(chats, coach, opened, isInSight = of.isChatInSight && of == pages.open)
            }
        }
    }
    return readings
}

@Composable
private fun StepSheets(opened: OpenRoadmap, work: RoadmapWork, pages: RoadmapPages) {
    whileOpen(pages.open.details)?.let { StepDetails(it.step, opened, work, pages) }

    pages.open.step?.let { draft ->
        NewStepSheet(
            draft,
            isOpen = draft.list == null && pages.open.about == null,
            opened,
            work.store.limits,
            work.isBusy,
            onChange = pages::change,
            onCreate = { work.create(draft.step.trimmed) },
            onList = pages::openPlace,
            onKinds = { pages.openAbout(AboutPage.Kinds) },
            onClose = {
                work.letGo(draft.step, opened)
                pages.closeStep()
            },
        )
    }

    pages.open.pasted?.let { pasted ->
        var plan by retain(pasted.text) { mutableStateOf<Plan?>(null) }
        LaunchedEffect(pasted.text) {
            plan = work.read(pasted.text, pasted.roadmap)
            // The text of a long plan went with an app that was ended.
            if (plan == null) pages.closePasted()
        }

        plan?.let { read ->
            PasteStepsSheet(
                read,
                pasted.refusal,
                work.isBusy,
                onAdd = { work.add(read, pasted.roadmap) },
                onClose = pages::closePasted,
            )
        }
    }
}

// Leads to what has been made, and away from what is gone. A refusal is told in the sheet that asked, or over the foot.
@Composable
private fun AnswersOf(work: RoadmapWork, pages: RoadmapPages, tell: (String) -> Unit) {
    val answer = work.answer
    val touch = rememberTouch()
    val refusal = when (answer) {
        is RoadmapWork.Answer.Refused -> refusalWords(answer.why)
        is RoadmapWork.Answer.NameRefused -> refusalWords(answer.why)
        else -> null
    }

    LaunchedEffect(answer) {
        if (answer == null) return@LaunchedEffect
        work.take(answer)

        when (answer) {
            is RoadmapWork.Answer.StepsMade -> {
                touch.done()
                answer.steps.firstOrNull()?.let(pages::reveal)
            }

            is RoadmapWork.Answer.RoadmapMade -> {
                touch.done()
                pages.show(answer.roadmap)
                work.remember(answer.roadmap)
            }

            RoadmapWork.Answer.FolderNamed -> {
                touch.done()
                pages.closeFolderNaming()
                pages.closeMoving()
            }

            is RoadmapWork.Answer.NameRefused -> {
                val naming = pages.open.list?.naming
                // The list may have been read since the tap, and has told of it then.
                val isTold = answer.why == Refusal.FolderGone && naming == null

                when {
                    isTold || refusal == null -> Unit
                    naming != null && answer.why != Refusal.FolderGone -> pages.nameFolder(naming.copy(refusal = answer.why))
                    else -> {
                        pages.closeFolderNaming()
                        tell(refusal)
                    }
                }
            }

            is RoadmapWork.Answer.Deleted -> {
                touch.done()
                when (val gone = answer.deletion) {
                    is Deletion.OfRoadmap -> pages.forget(gone.roadmap)
                    is Deletion.OfStep -> {
                        pages.closeChoice()
                        pages.forgetStep(gone.step)
                    }
                    is Deletion.OfSteps -> pages.closeChoice()
                    is Deletion.OfFolder -> gone.roadmaps.forEach(pages::forget)
                }
            }

            RoadmapWork.Answer.Reset -> touch.done()

            RoadmapWork.Answer.Recoloured -> {
                touch.done()
                pages.closeChoice()
            }

            is RoadmapWork.Answer.Refused -> {
                val step = pages.open.step
                val pasted = pages.open.pasted

                when {
                    step != null -> pages.change(step.copy(refusal = answer.why))
                    pasted != null -> pages.paste(pasted.copy(refusal = answer.why))
                    refusal != null -> tell(refusal)
                }
            }
        }
    }
}

// There is none only once all of them would be listed. What was set aside is reached from here, where no title has a menu.
@Composable
private fun NoRoadmap(
    menu: @Composable () -> Unit,
    roadmaps: Roadmaps,
    pages: RoadmapPages,
    onNew: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val awaits = roadmaps.awaits
    val setAside = roadmaps.asideCount

    RoomPage(bar = { TopBar(lead = menu) }, snackbar = snackbar) { inside ->
        Middle(inside) {
            if (awaits != null) {
                OnItsWay(awaits, isOneRoadmap = false)
                return@Middle
            }

            StatePage(
                Design.drawable.map,
                stringResource(R.string.no_roadmaps_yet),
                words = stringResource(R.string.a_goal_as_steps),
            ) {
                Button(stringResource(R.string.new_roadmap), onNew)
                if (roadmaps.folders.isNotEmpty()) {
                    Button(stringResource(R.string.all_roadmaps), pages::openList, style = ButtonStyle.Text, size = ButtonSize.Small)
                }
                if (setAside > 0) {
                    Button(counted(R.plurals.set_aside, setAside), pages::openSetAside, style = ButtonStyle.Text, size = ButtonSize.Small)
                }
            }
        }
    }
}
