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

    fun keep(note: NoteDraft) = ask(Act.KeepNote(note)) { act -> Answer.OfNote(act, store.keep(act.note)) }

    fun move(note: String, below: String?) = ask(Act.MoveNote(note, below)) { act -> Answer.OfNote(act, store.move(act.id, act.below)) }

    fun deleteNote(note: String) = ask(Act.DeleteNote(note)) { act -> Answer.OfNote(act, store.deleteNote(act.id)) }

    fun length(note: String): NoteLength = store.length(note)

    // Opens a new note once it has an id. Without one nothing new can begin, and the answer says so.
    fun begin(hint: NoteHint?, onBegun: (NoteDraft) -> Unit) {
        scope.launch {
            val id = store.newNoteId()
            if (id == null) answer = Answer.NoNoteBegun else onBegun(NoteDraft.new(id, hint))
        }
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
    }
}
