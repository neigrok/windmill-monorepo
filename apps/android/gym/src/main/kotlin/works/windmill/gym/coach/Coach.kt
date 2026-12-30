package works.windmill.gym.coach

import works.windmill.coach.CoachCalls
import works.windmill.coach.Conversations
import works.windmill.coach.TalkWork
import works.windmill.coach.Talks

// All that was said with Coach in the gym as it stands now, and the work on it, which outlives the screen. `onKeep` leads to
// an account for as long as nobody is signed in.
class Coach(
    val talks: GymTalks,
    val talk: TalkWork,
    val work: CoachWork,
    val calls: CoachCalls = CoachCalls(),
    val onKeep: (() -> Unit)? = null,
)

// What was said about the gym at one moment, and what came of it.
interface GymTalks : Talks<GymPart> {
    suspend fun conversations(): Conversations?

    suspend fun proposals(): Proposals?

    suspend fun notes(): Notes?
}

// What Coach's room in the gym keeps beside its conversations. By the time it answers, what it made is in the newest moment.
interface CoachRecords {
    // Whether what a proposal asks for is done, or that it shall not be. Neither is taken back.
    suspend fun decide(proposal: ProposalId, verdict: Verdict): Ended<DecisionRefusal>

    // An id for a new note, or none where it cannot be made.
    suspend fun newNoteId(): String?

    suspend fun keep(note: NoteDraft): Ended<NoteRefusal>

    // Below another note, or to the top where none is named.
    suspend fun move(note: String, below: String?): Ended<NoteRefusal>

    suspend fun deleteNote(note: String): Ended<NoteRefusal>

    // How long a note's text is by the measure of a save.
    fun length(note: String): NoteLength

    // Whether Coach speaks first, in a gym that nobody has used yet.
    suspend fun offersSetup(): Boolean

    // The person begins without Coach.
    suspend fun keepSetupAnswered()
}

// What became of something that was asked.
sealed interface Ended<out R> {
    data object Done : Ended<Nothing>

    // Nothing is written, and asking again may help.
    data object NotWritten : Ended<Nothing>

    data class Refused<R>(val why: R) : Ended<R>
}
