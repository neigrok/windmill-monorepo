package works.windmill.gym.coach

import java.time.Instant
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Routine

// A conversation with Coach as it stood when it was read, the first message first. It never changes, and a window of it is
// asked for while a frame is drawn, so it comes from memory.
interface Conversation {
    // Whether all of the gym is here. Until it is, nobody can say that the conversation, or a proposal made in it, is gone.
    val isWhole: Boolean

    // None where the conversation is not here, and then nothing is said in it.
    val title: String?
    val count: Int

    // Fewer than `size` where it ends, and none where one of them cannot be read.
    fun window(first: Int, size: Int): List<Message>?

    // Where a message stands, or none where it does not.
    fun place(message: String): Int?

    // What Coach read and made for an answer, call by call. None where nobody can say.
    suspend fun steps(answer: String): List<ReadStep>?
}

sealed interface Message {
    val id: String
    val text: String
    val at: Instant

    // Its pictures by their ids, whose bytes this phone may hold.
    data class Question(
        override val id: String,
        override val text: String,
        override val at: Instant,
        val pictures: List<String>,
    ) : Message

    data class Answer(
        override val id: String,
        override val text: String,
        override val at: Instant,
        val standing: Standing,
        // None while it is being written, and where it neither read nor made anything.
        val read: ReadLine?,
        // The proposals first, for they wait on the person.
        val made: List<Made>,
        // Coach was refused something that only a person who is signed in may have.
        val needsAccount: Boolean,
    ) : Message
}

// Where an answer stands with the person who waits for it.
sealed interface Standing {
    val isUnderWay: Boolean
        get() = when (this) {
            is Working, WorkingElsewhere -> true
            Whole, CutShort, Declined, Failed, Stopped, Interrupted -> false
        }

    // This phone's turn is not over. What it did last is none until it did something.
    data class Working(val latest: Ability?) : Standing

    data object WorkingElsewhere : Standing

    data object Whole : Standing

    // It ended before all was said.
    data object CutShort : Standing

    data object Declined : Standing

    data object Failed : Standing

    data object Stopped : Standing

    data object Interrupted : Standing
}

// What Coach may read and do in the gym.
enum class Ability {
    ListRoutines,
    ListMovements,
    ListWorkouts,
    ReadWorkout,
    ReadWorkouts,
    LastTime,
    LastTimes,
    ReadRecords,
    ListNotes,
    ListWeighIns,
    MakeRoutine,
    MakeMovement,
    SaveNote,
    EditNote,
    DeleteNote,
    ProposeRoutineChange,
    ProposeRoutineRemoval,
    ProposeWorkoutChange,
}

// What an answer rests on, in one line.
sealed interface ReadLine {
    data class Workouts(val count: Int, val weeks: Int) : ReadLine

    data object MovementHistory : ReadLine

    // It made something and looked at nothing first.
    data object Nothing : ReadLine
}

// Something Coach made that still stands, as it stands now.
sealed interface Made {
    data class OfRoutine(val routine: Routine) : Made

    data class OfMovement(val movement: Movement) : Made

    data class OfNote(val note: Note) : Made

    data class OfProposal(val proposal: Proposal) : Made

    data object GoneProposal : Made
}

data class ReadStep(val ability: Ability, val detail: StepDetail)

sealed interface StepDetail {
    // When the first and the last of them that are still there began, none where all are gone.
    data class Workouts(val count: Int, val weeks: Int, val began: ClosedRange<Instant>?) : StepDetail

    data class Notes(val count: Int) : StepDetail

    data class Routines(val names: List<String>) : StepDetail

    data class OfMade(val made: List<Made>) : StepDetail

    data object Nothing : StepDetail
}

// Every conversation as they stood when they were read, the one last spoken in first. They never change, and a window of
// them comes from memory.
interface Conversations {
    // Whether every conversation is here. Until it is, nobody can say that there is none.
    val isWhole: Boolean

    val count: Int

    // Something is typed or chosen for a conversation that has not begun.
    val hasUnsent: Boolean

    // Fewer than `size` where the list ends, and none where one of them cannot be read.
    fun window(first: Int, size: Int): List<ConversationRow>?

    fun place(conversation: String): Int?
}

// None is said in one that has only just begun.
data class ConversationRow(val id: String, val title: String, val lastSaidAt: Instant?, val comesTo: ComesTo)

// What a conversation came to, by the first of these that holds.
sealed interface ComesTo {
    data object Answering : ComesTo

    data object Interrupted : ComesTo

    data object Stopped : ComesTo

    // Something is typed there and not sent.
    data object Draft : ComesTo

    data class OfProposal(val proposal: Proposal) : ComesTo

    data class Routines(val count: Int) : ComesTo

    data object Words : ComesTo
}

// What stands beside a question that is not sent. A picture is the person's own, so none of these prints one.
sealed interface AskedPicture {
    val id: String

    // The one that was kept before.
    class Kept(override val id: String) : AskedPicture

    // One just chosen, under an id of its own, with the smaller JPEG that a model reads.
    class Chosen(
        override val id: String,
        val mediaType: String,
        val original: ByteArray,
        val model: ByteArray,
    ) : AskedPicture
}

// A picture that is kept, as the person chose it. Without its bytes this phone has it no more.
class KeptPicture(val id: String, val bytes: ByteArray?)

sealed interface SentPicture {
    class Here(val bytes: ByteArray) : SentPicture

    // Its bytes stay on the phone that sent it.
    data object Elsewhere : SentPicture

    data object Unread : SentPicture
}
