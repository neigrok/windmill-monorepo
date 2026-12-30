package works.windmill.gym.coach

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.coach.AskedActs

// What a person asks of Coach's proposals and notes, from the tap to its answer. It outlives the screen, and lives on the
// main thread.
class CoachWork(private val store: CoachRecords, private val scope: CoroutineScope) {
    private val asked = AskedActs<Act, Outcome>(scope)

    // The first decision that has no answer yet.
    val decision: Act.Decide? get() = asked.underWay.firstNotNullOfOrNull { it as? Act.Decide }

    fun isKeeping(note: String): Boolean = asked.underWay.any { it is Act.KeepNote && it.id == note }

    // The oldest that no screen has taken yet.
    val outcome: Outcome? get() = asked.outcome

    fun take(outcome: Outcome) = asked.take(outcome)

    // Whether Coach speaks first, asked once in the life of a room.
    suspend fun offersSetup(): Boolean = store.offersSetup()

    fun keepSetupAnswered() {
        scope.launch { store.keepSetupAnswered() }
    }

    fun decide(proposal: Proposal, verdict: Verdict) = asked.ask(Act.Decide(proposal, verdict)) { act ->
        Outcome.Decided(act, store.decide(act.proposal.id, act.verdict))
    }

    fun keep(note: NoteDraft) = asked.ask(Act.KeepNote(note)) { act -> Outcome.OfNote(act, store.keep(act.note)) }

    fun move(note: String, below: String?) =
        asked.ask(Act.MoveNote(note, below)) { act -> Outcome.OfNote(act, store.move(act.id, act.below)) }

    fun deleteNote(note: String) = asked.ask(Act.DeleteNote(note)) { act -> Outcome.OfNote(act, store.deleteNote(act.id)) }

    fun length(note: String): NoteLength = store.length(note)

    // Opens a new note once it has an id. Without one nothing new can begin, and the answer says so.
    fun begin(hint: NoteHint?, onBegun: (NoteDraft) -> Unit) {
        scope.launch {
            val id = store.newNoteId()
            if (id == null) asked.tell(Outcome.NoNoteBegun) else onBegun(NoteDraft.new(id, hint))
        }
    }

    sealed interface Act {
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

    sealed interface Outcome {
        data class Decided(val act: Act.Decide, val end: Ended<DecisionRefusal>) : Outcome

        data class OfNote(val act: Act.OfNote, val end: Ended<NoteRefusal>) : Outcome

        data object NoNoteBegun : Outcome
    }
}
