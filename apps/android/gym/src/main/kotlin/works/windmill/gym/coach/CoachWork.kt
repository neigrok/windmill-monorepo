package works.windmill.gym.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.gym.coach.field.TypedQuestion

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class CoachWork(private val store: TalkStore, private val scope: CoroutineScope) {
    // One act after another, in the order they were asked for. The same one is not asked for twice, so a second tap does
    // nothing a second time.
    private var asked by mutableStateOf(emptyList<Act>())
    private var answers by mutableStateOf(emptyList<Answer>())
    private val turns = Mutex()
    private val questions = mutableMapOf<String?, TypedQuestion>()

    // The first decision that has no answer yet.
    val decision: Act.Decide? get() = asked.firstNotNullOfOrNull { it as? Act.Decide }

    fun isKeeping(note: String): Boolean = asked.any { it is Act.KeepNote && it.id == note }

    // The oldest answer that no screen has taken yet.
    val answer: Answer? get() = answers.firstOrNull()

    // The one of a conversation, or of the next that begins, the same for as long as the app lives. It suspends so that no
    // drawing can begin one: what a drawing makes may be thrown away with it, and this stays.
    suspend fun question(conversation: String?): TypedQuestion =
        questions.getOrPut(conversation) { TypedQuestion(scope) { store.question(conversation) } }

    fun toQuestion(conversation: String?, act: TypedQuestion.() -> Unit) {
        scope.launch { question(conversation).act() }
    }

    // The question goes from its field once it stands in a conversation, and the one it began is opened.
    fun send(conversation: String?, sent: suspend (conversation: String?) -> String?) = toQuestion(conversation) {
        send {
            val standsIn = sent(conversation)
            if (conversation == null && standsIn != null) tell(Answer.Begun(standsIn))
            standsIn != null
        }
    }

    // For a drawing: none until somebody has begun it.
    fun begunQuestion(conversation: String?): TypedQuestion? = questions[conversation]

    // Whoever typed them signed out goes on with them as they sign in.
    fun followSignIn() = questions.values.forEach { scope.launch { it.followSignIn() } }

    // Whoever typed them has left. What was kept of them stays with that person's gym, and is read again only there.
    fun forgetQuestions() = questions.clear()

    fun tooLongBy(question: TypedQuestion): Int = maxOf(0, question.words.text.toString().toByteArray().size - questionBytes)

    val questionBytes: Int get() = store.questionBytes

    // Whether Coach speaks first, asked once in the life of a room.
    suspend fun offersSetup(): Boolean = store.offersSetup()

    fun keepSetupAnswered() {
        scope.launch { store.keepSetupAnswered() }
    }

    fun delete(conversation: String) = ask(Act.Delete(conversation)) { act ->
        Answer.Deleted(act.conversation, isGone = store.delete(act.conversation))
    }

    fun decide(proposal: Proposal, verdict: Verdict) = ask(Act.Decide(proposal, verdict)) { act ->
        Answer.Decided(act, store.decide(act.proposal.id, act.verdict))
    }

    fun keep(note: NoteDraft) = ask(Act.KeepNote(note)) { act -> Answer.OfNote(act, store.keep(act.note)) }

    fun move(note: String, below: String?) = ask(Act.MoveNote(note, below)) { act -> Answer.OfNote(act, store.move(act.id, act.below)) }

    fun deleteNote(note: String) = ask(Act.DeleteNote(note)) { act -> Answer.OfNote(act, store.deleteNote(act.id)) }

    var isReporting by mutableStateOf(false)
        private set

    // It waits for the network, and nothing else waits for it.
    fun report(report: AnswerReport, sent: suspend (AnswerReport) -> ReportTrouble?) {
        if (isReporting) return

        isReporting = true
        scope.launch {
            val trouble = sent(report)
            isReporting = false
            tell(Answer.Reported(report, trouble))
        }
    }

    fun length(note: String): NoteLength = store.length(note)

    // Opens a new note once it has an id. Without one nothing new can begin, and the answer says so.
    fun begin(hint: NoteHint?, onBegun: (NoteDraft) -> Unit) {
        scope.launch {
            val id = store.newNoteId()
            if (id == null) tell(Answer.NoNoteBegun) else onBegun(NoteDraft.new(id, hint))
        }
    }

    private fun <A : Act> ask(act: A, answered: suspend (A) -> Answer) {
        if (act in asked) return

        asked += act
        scope.launch {
            val given = turns.withLock { answered(act) }
            asked -= act
            tell(given)
        }
    }

    // The same words are not said twice in a row.
    private fun tell(given: Answer) {
        if (given !in answers) answers += given
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    fun take(taken: Answer) {
        answers -= taken
    }

    sealed interface Act {
        data class Delete(val conversation: String) : Act

        data class Decide(val proposal: Proposal, val verdict: Verdict) : Act

        sealed interface OfNote : Act {
            val id: String
        }

        data class KeepNote(val note: NoteDraft) : OfNote {
            override val id get() = note.id
        }

        data class MoveNote(override val id: String, val below: String?) : OfNote

        data class DeleteNote(override val id: String) : OfNote
    }

    sealed interface Answer {
        data class Deleted(val conversation: String, val isGone: Boolean) : Answer

        data class Decided(val act: Act.Decide, val outcome: Ended<DecisionRefusal>) : Answer

        data class OfNote(val act: Act.OfNote, val outcome: Ended<NoteRefusal>) : Answer

        data object NoNoteBegun : Answer

        // None where it came through.
        data class Reported(val report: AnswerReport, val trouble: ReportTrouble?) : Answer

        // The conversation that a question from a new chat began.
        data class Begun(val conversation: String) : Answer
    }
}
