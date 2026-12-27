package works.windmill.gym.routines

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class ProgramWork(val store: ProgramStore, private val scope: CoroutineScope) {
    // The routine that is being kept or deleted now.
    var underWay by mutableStateOf<String?>(null)
        private set

    // The routine that the person is asked about.
    var asked by mutableStateOf<Routine?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    fun save(draft: RoutineDraft) {
        if (underWay != null) return

        answer = null
        underWay = draft.id
        scope.launch {
            val kept = store.save(draft.save)
            underWay = null
            answer = when (kept) {
                Kept.Made -> Answer.Saved(draft.id)
                is Kept.Refused -> Answer.NotSaved(kept.why)
                Kept.NotWritten -> Answer.NotSaved(Refusal.Other)
            }
        }
    }

    fun ask(routine: Routine) {
        answer = null
        asked = routine
    }

    fun cancel() {
        asked = null
    }

    fun confirm() {
        val routine = asked ?: return
        asked = null
        if (underWay != null) return

        underWay = routine.id
        scope.launch {
            val isGone = store.delete(routine.id)
            underWay = null
            answer = if (isGone) Answer.Deleted(routine.id) else Answer.NotDeleted
        }
    }

    // An id for something new. Without one nothing new can begin, and the answer says so.
    suspend fun minted(mint: suspend ProgramStore.() -> String?): String? {
        val id = store.mint()
        if (id == null) answer = Answer.NotSaved(Refusal.Other)
        return id
    }

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    sealed interface Answer {
        data class Saved(val routine: String) : Answer

        data class NotSaved(val why: Refusal) : Answer

        data class Deleted(val routine: String) : Answer

        data object NotDeleted : Answer
    }
}
