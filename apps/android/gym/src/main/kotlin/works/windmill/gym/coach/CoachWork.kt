package works.windmill.gym.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class CoachWork(private val store: TalkStore, private val scope: CoroutineScope) {
    // One after another: what is asked for while another is under way waits for its turn.
    private val turns = Mutex()

    // The last conversation that is still there after all, until a screen has said so.
    var notDeleted by mutableStateOf<String?>(null)
        private set

    fun delete(conversation: String) {
        scope.launch {
            val isGone = turns.withLock { store.delete(conversation) }
            if (!isGone) notDeleted = conversation
        }
    }

    fun readAgain() {
        scope.launch { store.readAgain() }
    }

    fun forget(conversation: String) {
        if (notDeleted == conversation) notDeleted = null
    }
}
