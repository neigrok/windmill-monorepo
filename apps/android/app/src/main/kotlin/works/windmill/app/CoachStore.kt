package works.windmill.app

import works.windmill.core.AccountDoorCall
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.gym.coach.AnswerReport
import works.windmill.gym.coach.AskedPicture
import works.windmill.gym.coach.Conversation
import works.windmill.gym.coach.Conversations
import works.windmill.gym.coach.DecisionRefusal
import works.windmill.gym.coach.GymPart
import works.windmill.gym.coach.KeptPicture
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.coach.NoteRefusal
import works.windmill.gym.coach.Notes
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.Proposals
import works.windmill.gym.coach.SentPicture
import works.windmill.gym.coach.Verdict

// Where Coach's room in the gym is kept. Each reading is none where it could
// not be read, and what is done over one goes to the person it was read as, and to nobody else.
interface CoachStore : CoachQuestions {
    // One that is gone is read, and has no title.
    suspend fun conversation(id: String): Conversation<GymPart>?

    suspend fun conversations(): ConversationsMoment?

    // A picture of a message.
    suspend fun sentPicture(id: String): SentPicture

    suspend fun setup(): CoachSetup?

    suspend fun proposals(): ProposalsMoment?

    suspend fun notes(): NotesMoment?

    // How long a note's text is by the measure of a save.
    fun length(note: String): NoteLength

    // The most bytes a question may have.
    val questionBytes: Int
}

// What a person has to say to a product's Coach, or about it.
interface CoachQuestions {
    // The field of a conversation, or of the one that its question will begin, where none is named.
    suspend fun question(conversation: String?): QuestionMoment?

    // The call that reports an answer with its question and what the person adds. None where it is not here.
    suspend fun report(report: AnswerReport): AccountDoorCall?
}

interface ConversationsMoment : Conversations {
    // What Coach proposed in it stays.
    suspend fun delete(conversation: String): GymEnd<Nothing>
}

// What was typed and chosen in a chat when its field was opened.
interface QuestionMoment {
    val text: String
    val picture: KeptPicture?

    // In the place of all that was kept before. Nothing typed and no picture empties it.
    suspend fun keep(text: String, picture: AskedPicture?): GymEnd<Nothing>

    // Sends what is kept in it. None where nothing was begun, and the question is in its field still.
    fun begin(device: Device, account: String?): CoachTurn?
}

interface CoachSetup {
    // Whether Coach speaks first, in a gym that nobody has used yet.
    val isOffered: Boolean

    // The person answered Coach's first words, or sent them away.
    suspend fun keepAnswered()
}

interface ProposalsMoment : Proposals {
    suspend fun decide(proposal: ProposalId, verdict: Verdict): GymEnd<DecisionRefusal>
}

interface NotesMoment : Notes {
    suspend fun newId(): String?

    // As its editor was left, over the note it was opened with, or none for a new one.
    suspend fun save(id: String, isNew: Boolean, text: String): GymEnd<NoteRefusal>

    // Below another note, or to the top where none is named.
    suspend fun move(id: String, below: String?): GymEnd<NoteRefusal>

    suspend fun delete(id: String): GymEnd<NoteRefusal>
}
