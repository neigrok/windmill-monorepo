package works.windmill.roadmap.coach

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachWords
import works.windmill.coach.FieldKey
import works.windmill.coach.OverField
import works.windmill.coach.R as OfCoach
import works.windmill.coach.Standing
import works.windmill.coach.TalkWork
import works.windmill.coach.newestAnswer
import works.windmill.coach.read
import works.windmill.coach.told
import works.windmill.coach.words
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.DoorButton
import works.windmill.design.acts.DoorState
import works.windmill.design.acts.RoundDoor
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.board.FootDoor
import works.windmill.roadmap.coach.proposal.ProposalWork
import works.windmill.roadmap.isPhone
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.listing
import works.windmill.roadmap.stepTitle

// All that was said with Coach about roadmaps as it stands now, and the work on it, which outlives the screen. It is asked for
// each of these where that is drawn, for the calls change with every few words that Coach writes.
@Stable
interface Coach {
    val talks: RoadmapTalks
    val work: TalkWork
    val proposals: ProposalWork
    val calls: CoachCalls

    // The answer that ended last without anybody looking.
    val unseen: EndedAnswer?

    // Whoever looks at one that has ended there, or at a question that came back, knows of it.
    fun saw(about: FieldKey?, conversation: String?)
}

// An answer that this phone waited for. Where the question came back to its field there is no conversation.
data class EndedAnswer(val about: FieldKey?, val conversation: String?, val hasAnswer: Boolean)

// The way to Coach from one roadmap. Its words say what goes on behind it, and it leads to that first.
class CoachDoor(private val coach: Coach, private val pages: RoadmapPages, private val roadmap: String) : FootDoor {
    // About a step, or about the whole roadmap.
    fun ask(step: String?) = pages.askCoach(FieldKey(roadmap, step))

    @Composable
    override fun Wide(step: String?) = Way(step) { words, state, open -> DoorButton(words, Design.drawable.forum, open, state = state) }

    @Composable
    override fun Round(step: String?) = Way(step) { words, state, open -> RoundDoor(words, Design.drawable.forum, open, state) }

    @Composable
    private fun Way(step: String?, door: @Composable (words: String, state: DoorState, open: () -> Unit) -> Unit) {
        val awaited = coach.calls.awaited
        val unseen = coach.unseen

        if (awaited != null) {
            val conversation = awaited.conversation
            val talk = read(coach.talks, conversation, isInSight = conversation != null, awaited.textWrites) { conversation?.let { conversation(it) } }
            val standing = talk.told?.newestAnswer?.standing as? Standing.Working
            val words = standing?.words() ?: stringResource(OfCoach.string.coach_is_thinking)

            door(words, DoorState.Working) { if (conversation == null) ask(step) else pages.openChat(about = null, conversation) }
            return
        }

        if (unseen != null) {
            val words = stringResource(if (unseen.hasAnswer) R.string.answer_ready else R.string.coach_could_not_finish)

            door(words, DoorState.Waiting) { pages.openChat(unseen.about, unseen.conversation) }
            return
        }

        door(stringResource(R.string.ask_coach), DoorState.Resting) { ask(step) }
    }
}

// What Coach's pages say of the roadmaps. The field asks about a step by its name, and says nothing until that is known.
@Composable
internal fun roadmapCoachWords(subject: ChatSubject?) = CoachWords(
    hint = when (subject) {
        null -> ""
        is ChatSubject.OfStep -> stringResource(R.string.ask_about_step, stepTitle(subject.name))
        ChatSubject.EveryRoadmap, is ChatSubject.OfRoadmap, is ChatSubject.OfNewStep -> stringResource(R.string.ask_or_change)
    },
    notRead = if (isPhone()) R.string.copy_on_phone_unread else R.string.copy_on_device_unread,
    notAllHere = R.string.still_syncing,
    needsSignIn = R.string.roadmap_coach_needs_sign_in,
    needsConnection = R.string.asking_needs_connection,
    stillReadable = R.string.roadmap_still_readable,
    readTwiceCountsOnce = R.string.step_read_twice_counts_once,
)

// What a new chat is about, by the names of now.
internal suspend fun Roadmaps.subject(about: FieldKey): ChatSubject {
    val roadmap = about.of ?: return ChatSubject.EveryRoadmap
    val title = listing(roadmap)?.title
    val step = about.part ?: return ChatSubject.OfRoadmap(roadmap, title)

    val opened = (open(roadmap) as? Opening.Read)?.roadmap
    return ChatSubject.OfStep(step, opened?.page(step)?.step?.row?.title, roadmap, title)
}

// What one could ask, over the keyboard. A tap asks it.
@Composable
internal fun Suggestions(isAboutStep: Boolean, field: OverField) {
    val questions = if (isAboutStep) {
        listOf(R.string.how_do_i_start, R.string.add_a_subtask, R.string.what_does_it_open)
    } else {
        listOf(R.string.whats_next, R.string.is_this_realistic, R.string.review_links)
    }

    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(Space.close)) {
        for (question in questions) {
            val words = stringResource(question)
            Button(words, { field.onAsk(words) }, style = ButtonStyle.Offer, size = ButtonSize.Small)
        }
    }
}
