package works.windmill.roadmap.coach

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.coach.CoachFoot
import works.windmill.coach.Conversation
import works.windmill.coach.HistoryButton
import works.windmill.coach.HistoryPage
import works.windmill.coach.Narrowed
import works.windmill.coach.NewChatButton
import works.windmill.coach.OverField
import works.windmill.coach.OverTalk
import works.windmill.coach.PartsInSight
import works.windmill.coach.PhotoPage
import works.windmill.coach.R as OfCoach
import works.windmill.coach.Read
import works.windmill.coach.TalkPage
import works.windmill.coach.TalkPlace
import works.windmill.coach.answer.AnswerNames
import works.windmill.coach.field.PhotoSources
import works.windmill.coach.openTalk
import works.windmill.coach.read
import works.windmill.coach.told
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.coach.proposal.ProposalActs
import works.windmill.roadmap.coach.proposal.ProposalCard
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.listing
import works.windmill.roadmap.roadmapTitle

// Everything that Coach's pages share, from the room's side.
internal class ChatPlace(
    val coach: Coach,
    val pages: RoadmapPages,
    val roadmaps: Roadmaps,
    private val sources: PhotoSources,
    val inSight: PartsInSight<RoadmapPart>,
    val snacks: SnackbarHostState,
    val snackbar: @Composable () -> Unit,
) {
    // Made where it is drawn, for only that is to be drawn again as an answer grows.
    @Composable
    fun talk(open: OpenCoach?, subject: ChatSubject? = null) = TalkPlace(
        coach.talks,
        coach.work,
        coach.calls,
        ChatPages(pages, open),
        open?.about,
        roadmapCoachWords(subject),
        sources,
        inSight,
        snacks,
        snackbar,
    )
}

// The conversation that is open over one roadmap. It is held for as long as that is, so that Back from a page over it shows it
// as it was.
@Stable
internal class ChatReading {
    private class Last(val conversation: String?, val talk: Read<Conversation<RoadmapPart>>?)

    private var last by mutableStateOf(Last(conversation = null, talk = null))
    private var lastSubject by mutableStateOf<ChatSubject?>(null)

    // Where the names of the roadmap's steps lead in an answer.
    var names by mutableStateOf<AnswerNames?>(null)
        private set

    // None in a new chat.
    fun talk(open: OpenCoach): Read<Conversation<RoadmapPart>>? {
        val conversation = open.talk.conversation
        return if (last.conversation == conversation) last.talk else Read.Waiting.takeIf { conversation != null }
    }

    fun subject(open: OpenCoach): ChatSubject? = lastSubject?.takeIf { it.field == open.about }

    @Composable
    fun Following(place: ChatPlace, open: OpenCoach, opened: OpenRoadmap?, isInSight: Boolean) {
        val conversation = open.talk.conversation
        val nowTalk = openTalk(place.talk(open), isInSight)
        val nowSubject = readSubject(place, open, isInSight)
        val own = opened?.takeIf { it.id == open.about?.of }
        val nowNames = own?.let { read(it, "names", isInSight) { names() }.told }
        val links = remember(nowNames) { nowNames?.let(::AnswerNames) }

        SideEffect {
            last = Last(conversation, nowTalk)
            // Until the names of now are read, those before them hold.
            if (nowSubject != null) lastSubject = nowSubject
            names = links
        }

        LaunchedEffect(nowSubject) { if (nowSubject != null && conversation != null) place.pages.knowAbout(conversation, nowSubject.field) }

        val unseen = place.coach.unseen
        LaunchedEffect(unseen, open.about, conversation, isInSight) { if (isInSight) place.coach.saw(open.about, conversation) }
    }

    @Composable
    private fun readSubject(place: ChatPlace, open: OpenCoach, isInSight: Boolean): ChatSubject? {
        val conversation = open.talk.conversation
        if (conversation != null) return read(place.coach.talks, conversation, isInSight) { subject(conversation) }.told

        val about = open.about ?: return null
        return read(place.roadmaps, about, isInSight) { subject(about) }.told
    }
}

@Composable
internal fun ChatPage(roadmap: String, open: OpenCoach, reading: ChatReading, place: ChatPlace) {
    val pages = place.pages
    val subject = reading.subject(open)
    val talk = place.talk(open, subject)
    val conversation = reading.talk(open)
    val suggestions = @Composable { field: OverField ->
        if (field.isTyping) Suggestions(isAboutStep = open.about?.part != null, field)
    }

    RoomPage(
        bar = {
            TopBar(stringResource(OfCoach.string.coach), line = subject?.line(), lead = { BackButton(pages::leaveChat) }) {
                HistoryButton(talk.pages)
                NewChatButton(talk.pages)
            }
        },
        foot = { CoachFoot(talk, conversation, over = suggestions.takeIf { talk.calls.awaited == null }) },
        snackbar = place.snackbar,
    ) { inside ->
        Box(Modifier.padding(inside)) {
            TalkPage(talk, conversation, names = reading.names, onName = pages::visit) { part ->
                when (part) {
                    is RoadmapPart.Wrote -> {
                        val receipt = part.receipt
                        val leads = receipt.isThere && receipt.roadmap == roadmap
                        ReceiptLine(receipt, onStep = { pages.visit(receipt.step) }.takeIf { leads })
                    }
                    is RoadmapPart.Proposed -> {
                        val work = place.coach.proposals
                        val id = part.proposal.id
                        val reject = { open.talk.conversation?.let { work.reject(it, id) } ?: Unit }
                        ProposalCard(part.proposal, ProposalActs(work.underWay != null, onOpen = { pages.openReview(id) }, onReject = reject))
                    }
                }
            }
        }
    }
}

// What a person is asked and told of the conversations, whichever page is on top.
@Composable
internal fun OverChats(open: OpenCoach?, place: ChatPlace) {
    OverTalk(place.talk(open))
    AnsweredProposals(open, place)
}

// What the history shows: all of it with what is said about the open roadmap first, or that about one roadmap alone.
private data class Shown(val current: String, val only: String?)

@Composable
internal fun ChatHistory(roadmap: String, open: OpenCoach, place: ChatPlace) {
    val shown = Shown(roadmap, open.only)
    val conversations = read(place.coach.talks, shown, isInSight = open.talk.isHistory) { conversations(shown.current, shown.only) }
    val every = stringResource(R.string.every_roadmap)
    val by = open.only?.let { roadmapTitle(place.roadmaps.listing(it)?.title) } ?: every

    val narrowed = Narrowed(by) { isOpen, onClose ->
        Menu(isOpen, onClose, minWidth = 248.dp) {
            val choose = { only: String? ->
                onClose()
                place.pages.narrowHistory(only)
            }

            MenuChoice(every, chosen = open.only == null, onClick = { choose(null) })
            for (listing in place.roadmaps.listed) {
                MenuChoice(roadmapTitle(listing.title, listing.isOnItsWay), chosen = open.only == listing.id, onClick = { choose(listing.id) })
            }
        }
    }
    HistoryPage(place.talk(open), conversations, narrowed)
}

@Composable
internal fun ChatPhoto(open: OpenCoach, place: ChatPlace) = PhotoPage(place.talk(open))
