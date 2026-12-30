package works.windmill.roadmap.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.Conversation
import works.windmill.coach.ConversationRow
import works.windmill.coach.Conversations
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.ReadStep
import works.windmill.coach.RowsFake
import works.windmill.coach.SentPicture
import works.windmill.coach.TalkFake
import works.windmill.coach.TalkStore
import works.windmill.coach.TalkWork
import works.windmill.coach.Worded
import works.windmill.coach.field.FieldFake
import works.windmill.coach.field.QuestionField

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

// Conversations in memory, the one last spoken in first, and what goes on with Coach.
class CoachFake(scope: CoroutineScope, chats: List<FakeChat> = emptyList()) : Coach, TalkStore {
    private var chats = chats
        set(value) {
            field = value
            talks = Shown(value, isWhole)
        }

    var isWhole = true
        set(value) {
            field = value
            talks = Shown(chats, value)
        }

    override var talks by mutableStateOf<RoadmapTalks>(Shown(chats, isWhole = true))
        private set
    override val work = TalkWork(this, scope)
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

    private class Shown(private val chats: List<FakeChat>, private val isWhole: Boolean) : RoadmapTalks {
        override val today: LocalDate = LocalDate.parse("2030-01-31")

        private fun find(id: String) = chats.find { it.id == id }

        override suspend fun conversation(id: String): Conversation<RoadmapPart> {
            val chat = find(id) ?: return TalkFake(title = null, emptyList(), isWhole)
            return TalkFake(chat.title, chat.messages, isWhole, chat.steps)
        }

        override suspend fun conversations(current: String, only: String?): Conversations {
            val (first, others) = chats.filter { only == null || it.subject.field.of == only }.partition { it.subject.field.of == current }
            val rows = (first + others).map { ConversationRow(it.id, it.title, it.messages.last().at, it.comesTo, it.subject, it.goesWithIt) }

            return RowsFake(rows, isWhole, current = first.size)
        }

        override suspend fun subject(conversation: String) = find(conversation)?.subject

        override suspend fun sentPicture(id: String): SentPicture = SentPicture.Elsewhere
    }
}
