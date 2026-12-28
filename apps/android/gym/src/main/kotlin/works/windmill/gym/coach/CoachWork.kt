package works.windmill.gym.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class CoachWork(private val store: TalkStore, private val scope: CoroutineScope) {
    // One act at a time, so a second tap decides nothing a second time.
    var underWay by mutableStateOf<Act?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    fun delete(conversation: String) = ask(Act.Delete(conversation)) { act ->
        Answer.Deleted(act.conversation, isGone = store.delete(act.conversation))
    }

    fun decide(proposal: Proposal, verdict: Verdict) = ask(Act.Decide(proposal, verdict)) { act ->
        Answer.Decided(act, store.decide(act.proposal.id, act.verdict))
    }

    private fun <A : Act> ask(act: A, answered: suspend (A) -> Answer) {
        if (underWay != null) return

        answer = null
        underWay = act
        scope.launch {
            val given = answered(act)
            underWay = null
            answer = given
        }
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    sealed interface Act {
        data class Delete(val conversation: String) : Act

        data class Decide(val proposal: Proposal, val verdict: Verdict) : Act
    }

    sealed interface Answer {
        data class Deleted(val conversation: String, val isGone: Boolean) : Answer

        data class Decided(val act: Act.Decide, val decision: Decision) : Answer
    }
}
