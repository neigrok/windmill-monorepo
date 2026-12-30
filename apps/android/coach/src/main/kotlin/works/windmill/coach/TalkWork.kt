package works.windmill.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.coach.field.TypedQuestion
import works.windmill.design.over.ReportTrouble

// What a person asks of the conversations with Coach, from the tap to its answer. It outlives the screen, and lives on the
// main thread.
class TalkWork(private val store: TalkStore, private val scope: CoroutineScope) {
    private val questions = mutableMapOf<FieldKey, TypedQuestion>()
    private val asked = AskedActs<String, Outcome>(scope)

    // The oldest that no screen has taken yet.
    val outcome: Outcome? get() = asked.outcome

    fun take(outcome: Outcome) = asked.take(outcome)

    // The one of a field, the same for as long as the app lives. It suspends so that no drawing can begin one: what a drawing
    // makes may be thrown away with it, and this stays.
    suspend fun question(field: FieldKey): TypedQuestion =
        questions.getOrPut(field) { TypedQuestion(scope) { store.question(field) } }

    fun toQuestion(field: FieldKey, act: TypedQuestion.() -> Unit) {
        scope.launch { question(field).act() }
    }

    // The question goes from its field once it stands in a conversation, and the one it began is opened.
    fun send(field: FieldKey, conversation: String?, sent: suspend (FieldKey, String?) -> String?) = toQuestion(field) {
        send {
            val standsIn = sent(field, conversation)
            if (conversation == null && standsIn != null) asked.tell(Outcome.Begun(field, standsIn))
            standsIn != null
        }
    }

    // For a drawing: none until somebody has begun it.
    fun begunQuestion(field: FieldKey): TypedQuestion? = questions[field]

    // Whoever typed them signed out goes on with them as they sign in.
    fun followSignIn() = questions.values.forEach { scope.launch { it.followSignIn() } }

    // Whoever typed them has left. What was kept of them stays with that person's product, and is read again only there.
    fun forgetQuestions() = questions.clear()

    fun tooLongBy(question: TypedQuestion): Int = maxOf(0, question.words.text.toString().toByteArray().size - questionBytes)

    val questionBytes: Int get() = store.questionBytes

    fun delete(conversation: String) = asked.ask(conversation) { Outcome.Deleted(it, isGone = store.delete(it)) }

    var isReporting by mutableStateOf(false)
        private set

    // It waits for the network, and nothing else waits for it.
    fun report(report: AnswerReport, sent: suspend (AnswerReport) -> ReportTrouble?) {
        if (isReporting) return

        isReporting = true
        scope.launch {
            val trouble = sent(report)
            isReporting = false
            asked.tell(Outcome.Reported(report, trouble))
        }
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    sealed interface Outcome {
        data class Deleted(val conversation: String, val isGone: Boolean) : Outcome

        // None where it came through.
        data class Reported(val report: AnswerReport, val trouble: ReportTrouble?) : Outcome

        // The conversation that a question from a new chat began.
        data class Begun(val field: FieldKey, val conversation: String) : Outcome
    }
}
