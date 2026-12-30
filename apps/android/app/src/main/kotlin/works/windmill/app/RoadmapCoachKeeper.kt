package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import works.windmill.app.ai.RunningTurn
import works.windmill.coach.CoachCalls
import works.windmill.coach.Conversation
import works.windmill.coach.Conversations
import works.windmill.coach.FieldKey
import works.windmill.coach.SentPicture
import works.windmill.coach.Standing
import works.windmill.coach.TalkStore
import works.windmill.coach.TalkWork
import works.windmill.coach.field.QuestionField
import works.windmill.coach.newestAnswer
import works.windmill.core.TurnOver
import works.windmill.roadmap.coach.ChatSubject
import works.windmill.roadmap.coach.Coach
import works.windmill.roadmap.coach.EndedAnswer
import works.windmill.roadmap.coach.RoadmapPart
import works.windmill.roadmap.coach.RoadmapTalks
import works.windmill.roadmap.coach.proposal.FoundProposal
import works.windmill.roadmap.coach.proposal.OpenProposal
import works.windmill.roadmap.coach.proposal.ProposalEnd
import works.windmill.roadmap.coach.proposal.ProposalRefusal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposalStore
import works.windmill.roadmap.coach.proposal.ProposalWork
import works.windmill.roadmap.kept.Roadmaps

// Where Roadmap's conversations with Coach are kept. Each reading is none where it could not be read.
interface RoadmapCoachStore : CoachQuestions {
    // One that is gone is read, and has no title.
    suspend fun conversation(id: String): Conversation<RoadmapPart>?

    suspend fun subject(conversation: String): ChatSubject?

    // Those about the `current` roadmap stand first. Where `only` one is asked for there are no others.
    suspend fun conversations(current: String? = null, only: String? = null): RoadmapConversations?

    suspend fun proposal(conversation: String, id: String): FoundProposal?

    // Of each of these the end is none where nobody knows whether it was written.
    suspend fun apply(proposal: OpenProposal): ProposalEnd?

    suspend fun reject(conversation: String, proposal: String): ProposalEnd?

    // A picture of a message.
    suspend fun sentPicture(id: String): SentPicture

    // The most bytes a question may have.
    val questionBytes: Int
}

interface RoadmapConversations : Conversations {
    // What Coach proposed in it goes too.
    suspend fun delete(conversation: String): RoadmapEnd<Unit>
}

// Roadmap's Coach while the app lives. What was said is read again with each newer moment of the roadmaps, whose steps it
// names, and with each change that the roadmaps themselves do not see. What the person decides on a proposal changes both, so
// `readBoth` is asked then.
class RoadmapCoachKeeper(
    private val store: RoadmapCoachStore,
    private val roadmaps: () -> Roadmaps?,
    private val asked: () -> CoachCalls,
    private val readBoth: suspend () -> Unit,
    private val now: () -> Instant,
    scope: CoroutineScope,
) : Coach, TalkStore, ProposalStore {
    private var changes by mutableIntStateOf(0)

    override val talks: RoadmapTalks by derivedStateOf {
        roadmaps()
        changes
        ReadTalks()
    }
    override val work = TalkWork(this, scope)
    override val proposals = ProposalWork(this, scope)
    override val calls get() = asked()

    // For as long as the app lives, the last one last.
    private var ended by mutableStateOf(emptyList<EndedAnswer>())
    override val unseen get() = ended.lastOrNull()

    // Where the question is in its field again the conversation that it began is gone.
    suspend fun hearEnd(turn: RunningTurn, over: TurnOver) {
        val conversation = turn.conversation?.let { store.conversation(it) }?.takeIf { it.title != null }
        if (conversation == null && turn.field == null) return

        val hasAnswer = when (over) {
            is TurnOver.Recorded -> when (conversation?.newestAnswer?.standing) {
                // Whoever pressed Stop knows of it.
                Standing.Stopped -> return
                Standing.Whole, Standing.CutShort, Standing.Declined -> true
                Standing.Failed, Standing.Interrupted, is Standing.Working, Standing.WorkingElsewhere, null -> false
            }
            is TurnOver.Withdrawn, is TurnOver.Unrecorded -> false
            TurnOver.Gone -> return
        }
        ended += EndedAnswer(turn.field, turn.conversation.takeIf { conversation != null }, hasAnswer)
    }

    override fun saw(about: FieldKey?, conversation: String?) {
        ended = ended.filter { if (it.conversation == null) it.about != about else it.conversation != conversation }
    }

    fun forgetEnded() {
        ended = emptyList()
    }

    override suspend fun delete(conversation: String): Boolean {
        val end = store.conversations()?.delete(conversation) ?: return false
        val isGone = when (end) {
            is RoadmapEnd.Done -> true
            is RoadmapEnd.Refused, RoadmapEnd.NotWritten -> false
            RoadmapEnd.NotKnown -> store.conversations()?.let { it.place(conversation) == null } == true
        }
        if (isGone) ended = ended.filter { it.conversation != conversation }
        readAgain()

        return isGone
    }

    override suspend fun apply(conversation: String, proposal: OpenProposal) = decided(conversation, proposal.id, store.apply(proposal))

    override suspend fun reject(conversation: String, proposal: String) =
        decided(conversation, proposal, store.reject(conversation, proposal))

    // Where nobody knows whether it was written, how the proposal stands says so.
    private suspend fun decided(conversation: String, proposal: String, end: ProposalEnd?): ProposalEnd {
        val known = end ?: when (val found = store.proposal(conversation, proposal)) {
            is FoundProposal.Open -> found.proposal.read.standing.takeIf { it != ProposalStanding.Waiting }?.let(ProposalEnd::Stands)
            FoundProposal.Gone -> ProposalEnd.Refused(ProposalRefusal.Gone)
            null -> null
        }
        readBoth()

        return known ?: ProposalEnd.NotWritten
    }

    override suspend fun question(field: FieldKey): QuestionField? = store.question(field)?.let { KeptQuestion(store, field, it) }

    override val questionBytes get() = store.questionBytes

    override suspend fun readAgain() {
        changes++
    }

    private inner class ReadTalks : RoadmapTalks {
        override val today: LocalDate by lazy { now().atZone(ZoneId.systemDefault()).toLocalDate() }

        override suspend fun conversation(id: String) = store.conversation(id)

        override suspend fun subject(conversation: String) = store.subject(conversation)

        override suspend fun conversations(current: String, only: String?) = store.conversations(current, only)

        override suspend fun proposal(conversation: String, id: String) = store.proposal(conversation, id)

        override suspend fun sentPicture(id: String) = store.sentPicture(id)
    }
}
