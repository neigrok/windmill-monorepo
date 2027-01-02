package works.windmill.roadmap.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.Conversation
import works.windmill.coach.ConversationRow
import works.windmill.coach.Conversations
import works.windmill.coach.FieldFake
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.ReadStep
import works.windmill.coach.RowsFake
import works.windmill.coach.SentPicture
import works.windmill.coach.TalkFake
import works.windmill.coach.TalkStore
import works.windmill.coach.TalkWork
import works.windmill.coach.Worded
import works.windmill.coach.field.QuestionField
import works.windmill.roadmap.coach.proposal.FoundProposal
import works.windmill.roadmap.coach.proposal.OpenProposal
import works.windmill.roadmap.coach.proposal.Proposal
import works.windmill.roadmap.coach.proposal.ProposalEnd
import works.windmill.roadmap.coach.proposal.ProposalInShort
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.coach.proposal.ProposalStore
import works.windmill.roadmap.coach.proposal.ProposalWork
import works.windmill.roadmap.kept.ProposedGraph

// One conversation about roadmaps, with what each of its answers read.
data class FakeChat(
    val id: String,
    val subject: ChatSubject,
    val messages: List<Message<RoadmapPart>>,
    val title: String = "Big talk",
    val steps: Map<String, List<ReadStep>> = emptyMap(),
    val comesTo: ComesTo = ComesTo.Words,
    val goesWithIt: Worded? = null,
)

// A proposal as it stands, with what it does to the map of its roadmap.
data class FakeProposal(override val id: String, override val read: Proposal, val graph: ProposedGraph? = null) : OpenProposal {
    override suspend fun graph() = graph

    val inShort get() = ProposalInShort(id, read.roadmap, read.standing, read.changes.size, read.changes.take(3).map { it.change })

    fun standing(standing: ProposalStanding) = copy(read = read.copy(standing = standing))
}

// Conversations in memory, the one last spoken in first, and what goes on with Coach.
class CoachFake(scope: CoroutineScope, chats: List<FakeChat> = emptyList(), proposed: List<FakeProposal> = emptyList()) :
    Coach, TalkStore, ProposalStore {
    private var chats = chats
        set(value) {
            field = value
            talks = Shown(value, isWhole, proposed)
        }

    // An answer that made one shows it as it stands here.
    var proposed = proposed
        set(value) {
            field = value
            talks = Shown(chats, isWhole, value)
        }

    var isWhole = true
        set(value) {
            field = value
            talks = Shown(chats, value, proposed)
        }

    override var talks by mutableStateOf<RoadmapTalks>(Shown(chats, isWhole = true, proposed))
        private set
    override val work = TalkWork(this, scope)
    override val proposals = ProposalWork(this, scope)
    override var calls by mutableStateOf(CoachCalls())
    override var unseen by mutableStateOf<EndedAnswer?>(null)

    // What the room showed, in turn, as soon as it was in sight.
    val seen = mutableListOf<Pair<FieldKey?, String?>>()

    override fun saw(about: FieldKey?, conversation: String?) {
        seen += about to conversation
        if (unseen?.conversation == conversation) unseen = null
    }

    fun tell(chat: FakeChat) {
        chats = listOf(chat) + chats.filter { it.id != chat.id }
    }

    override suspend fun delete(conversation: String): Boolean {
        chats = chats.filter { it.id != conversation }
        return true
    }

    // By what they are about, with all that was kept in them, in turn.
    val typed = mutableMapOf<FieldKey, FieldFake>()

    override suspend fun question(field: FieldKey): QuestionField = typed.getOrPut(field, ::FieldFake)

    override val questionBytes = 40

    override suspend fun readAgain() = Unit

    // What was asked of it, in turn, and what comes of that where it is not done.
    val decided = mutableListOf<Pair<String, ProposalStanding>>()
    var comesTo: ProposalEnd? = null
    var held: CompletableDeferred<Unit>? = null

    override suspend fun apply(conversation: String, proposal: OpenProposal) = decide(proposal.id, ProposalStanding.Applied)

    override suspend fun reject(conversation: String, proposal: String) = decide(proposal, ProposalStanding.Rejected)

    private suspend fun decide(id: String, standing: ProposalStanding): ProposalEnd {
        decided += id to standing
        held?.await()
        val end = comesTo ?: ProposalEnd.Stands(standing)
        if (end is ProposalEnd.Stands) proposed = proposed.map { if (it.id == id) it.standing(end.standing) else it }

        return end
    }

    private class Shown(
        private val chats: List<FakeChat>,
        private val isWhole: Boolean,
        private val proposed: List<FakeProposal>,
    ) : RoadmapTalks {
        override val today: LocalDate = LocalDate.parse("2030-01-31")

        private fun find(id: String) = chats.find { it.id == id }

        override suspend fun conversation(id: String): Conversation<RoadmapPart> {
            val chat = find(id) ?: return TalkFake(title = null, emptyList(), isWhole)
            return TalkFake(chat.title, chat.messages.map(::asItStands), isWhole, chat.steps)
        }

        private fun asItStands(message: Message<RoadmapPart>): Message<RoadmapPart> {
            if (message !is Message.Answer) return message

            val parts = message.parts.map { part ->
                when (part) {
                    is RoadmapPart.Wrote -> part
                    is RoadmapPart.Proposed -> RoadmapPart.Proposed(proposed.find { it.id == part.proposal.id }?.inShort ?: part.proposal)
                }
            }
            return message.copy(parts = parts)
        }

        override suspend fun proposal(conversation: String, id: String): FoundProposal? =
            if (isWhole) proposed.find { it.id == id }?.let(FoundProposal::Open) ?: FoundProposal.Gone else null

        override suspend fun conversations(current: String, only: String?): Conversations {
            val (first, others) = chats.filter { only == null || it.subject.field.of == only }.partition { it.subject.field.of == current }
            val rows = (first + others).map { ConversationRow(it.id, it.title, it.messages.last().at, it.comesTo, it.subject, it.goesWithIt) }

            return RowsFake(rows, isWhole, current = first.size)
        }

        override suspend fun subject(conversation: String) = find(conversation)?.subject

        override suspend fun sentPicture(id: String): SentPicture = SentPicture.Elsewhere
    }
}
