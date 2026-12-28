package works.windmill.gym.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class CoachWork(private val store: TalkStore, private val scope: CoroutineScope) {
    // The conversation that is being deleted.
    var underWay by mutableStateOf<String?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    fun delete(conversation: String) {
        if (underWay != null) return

        answer = null
        underWay = conversation
        scope.launch {
            val isGone = store.delete(conversation)
            underWay = null
            answer = Answer(conversation, isGone)
        }
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    data class Answer(val conversation: String, val isGone: Boolean)
}
