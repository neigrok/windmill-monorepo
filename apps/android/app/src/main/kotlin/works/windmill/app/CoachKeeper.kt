package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import works.windmill.gym.coach.AskedPicture
import works.windmill.gym.coach.CoachRecords
import works.windmill.gym.coach.DecisionRefusal
import works.windmill.gym.coach.Ended
import works.windmill.gym.coach.GymTalks
import works.windmill.gym.coach.Note
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.coach.NoteRefusal
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.TalkStore
import works.windmill.gym.coach.Verdict
import works.windmill.gym.coach.field.QuestionField

// What was said with Coach, beside the newest moment of the gym: whatever changes one is read again with it.
class CoachKeeper(private val store: CoachStore, private val newest: NewestGym, private val now: () -> Instant) :
    TalkStore, CoachRecords {
    // None until the gym is read for the first time.
    val talks: GymTalks? by derivedStateOf { newest.moment?.let { ReadTalks() } }

    override suspend fun delete(conversation: String): Boolean {
        val end = store.conversations()?.delete(conversation) ?: return false
        val isGone = when (end) {
            GymEnd.Done -> true
            is GymEnd.Refused, GymEnd.NotWritten -> false
            GymEnd.NotKnown -> store.conversations()?.let { it.place(conversation) == null } == true
        }
        newest.readAgain()

        return isGone
    }

    override suspend fun decide(proposal: ProposalId, verdict: Verdict): Ended<DecisionRefusal> {
        val end = store.proposals()?.decide(proposal, verdict) ?: return Ended.NotWritten

        return ended(end) { stands(proposal, verdict) }
    }

    private suspend fun stands(proposal: ProposalId, verdict: Verdict): Boolean =
        store.proposals()?.find(proposal)?.standing == ProposalStanding.Decided(verdict)

    override suspend fun newNoteId(): String? = store.notes()?.newId()

    // The text it was opened with is compared here, so a note that changed since is not written over, whatever moment is read.
    override suspend fun keep(note: NoteDraft): Ended<NoteRefusal> {
        val notes = store.notes() ?: return Ended.NotWritten
        val kept = notes.all.find { it.id == note.id }

        if (!note.isNew && kept == null) return Ended.Refused(if (notes.isWhole) NoteRefusal.Gone else NoteRefusal.Other)
        if (!note.isNew && kept?.text != note.opened) return Ended.Refused(NoteRefusal.ChangedElsewhere)

        return ended(notes.save(note.id, note.isNew, note.text)) { this.note(note.id)?.text == note.text.trim() }
    }

    override suspend fun move(note: String, below: String?): Ended<NoteRefusal> {
        val notes = store.notes() ?: return Ended.NotWritten

        return ended(notes.move(note, below)) {
            val order = store.notes()?.all.orEmpty().map(Note::id)
            note in order && order.getOrNull(order.indexOf(note) - 1) == below
        }
    }

    override suspend fun deleteNote(note: String): Ended<NoteRefusal> {
        val notes = store.notes() ?: return Ended.NotWritten

        return ended(notes.delete(note)) { store.notes()?.all?.none { it.id == note } == true }
    }

    override fun length(note: String): NoteLength = store.length(note)

    override suspend fun question(conversation: String?): QuestionField? = store.question(conversation)?.let { KeptQuestion(conversation, it) }

    // Nothing else shows what is typed, so the gym is not read again at each letter.
    private inner class KeptQuestion(private val conversation: String?, private val kept: QuestionMoment) : QuestionField {
        override val text get() = kept.text
        override val picture get() = kept.picture

        override suspend fun keep(text: String, picture: AskedPicture?): Boolean = when (kept.keep(text, picture)) {
            GymEnd.Done -> true
            is GymEnd.Refused, GymEnd.NotWritten -> false
            GymEnd.NotKnown -> isKept(text, picture)
        }

        private suspend fun isKept(text: String, picture: AskedPicture?): Boolean {
            val now = store.question(conversation) ?: return false

            return now.text == text && now.picture?.id == picture?.id
        }
    }

    override val questionBytes: Int get() = store.questionBytes

    override suspend fun offersSetup(): Boolean = store.setup()?.isOffered == true

    override suspend fun keepSetupAnswered() {
        store.setup()?.keepAnswered()
    }

    private suspend fun note(id: String): Note? = store.notes()?.all?.find { it.id == id }

    // Where nobody knows whether it was written, `isDone` looks.
    private suspend fun <R> ended(end: GymEnd<R>, isDone: suspend () -> Boolean): Ended<R> {
        val outcome = when (end) {
            GymEnd.Done -> Ended.Done
            is GymEnd.Refused -> Ended.Refused(end.why)
            GymEnd.NotWritten -> Ended.NotWritten
            GymEnd.NotKnown -> if (isDone()) Ended.Done else Ended.NotWritten
        }
        newest.readAgain()

        return outcome
    }

    override suspend fun readAgain() {
        newest.readAgain()
    }

    private inner class ReadTalks : GymTalks {
        override val today: LocalDate by lazy { now().atZone(ZoneId.systemDefault()).toLocalDate() }

        override suspend fun conversation(id: String) = store.conversation(id)

        override suspend fun conversations() = store.conversations()

        override suspend fun proposals() = store.proposals()

        override suspend fun notes() = store.notes()

        override suspend fun sentPicture(id: String) = store.sentPicture(id)
    }
}
