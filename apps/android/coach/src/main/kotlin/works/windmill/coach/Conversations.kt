package works.windmill.coach

import androidx.compose.runtime.Composable
import java.time.Instant
import works.windmill.design.words.Dates

// Words that a product has for itself, in the person's language.
interface Worded {
    @Composable
    fun words(): String
}

// What stands under an answer and only its product has: a proposal, or something that was made.
interface AnswerPart {
    // No other part of the same answer has it.
    val key: String

    // One card stands further from another than the rest does.
    val isCard: Boolean
}

// A conversation with Coach as it stood when it was read, the first message first. It never changes, and a window of it is
// asked for while a frame is drawn, so it comes from memory.
interface Conversation<out P : AnswerPart> {
    // Whether all that the product keeps is here. Until it is, nobody can say that the conversation, or a proposal made in it, is gone.
    val isWhole: Boolean

    // None where the conversation is not here, and then nothing is said in it.
    val title: String?
    val count: Int

    // Fewer than `size` where it ends, and none where one of them cannot be read.
    fun window(first: Int, size: Int): List<Message<P>>?

    // Where a message stands, or none where it does not.
    fun place(message: String): Int?

    // What Coach read and made for an answer, call by call. None where nobody can say.
    suspend fun steps(answer: String): List<ReadStep>?
}

sealed interface Message<out P : AnswerPart> {
    val id: String
    val text: String

    // None of an old one that does not say.
    val at: Instant?

    // Its pictures by their ids, whose bytes this phone may hold.
    data class Question(
        override val id: String,
        override val text: String,
        override val at: Instant?,
        val pictures: List<String>,
    ) : Message<Nothing>

    data class Answer<out P : AnswerPart>(
        override val id: String,
        override val text: String,
        override val at: Instant?,
        val standing: Standing,
        // What it rests on, in one line. None while it is being written, and where it neither read nor made anything.
        val read: Worded?,
        // In the order in which they stand, what waits on the person first.
        val parts: List<P>,
        // Coach was refused something that only a person who is signed in may have.
        val needsAccount: Boolean,
    ) : Message<P>
}

// Where an answer stands with the person who waits for it.
sealed interface Standing {
    val isUnderWay: Boolean
        get() = when (this) {
            is Working, WorkingElsewhere -> true
            Whole, CutShort, Declined, Failed, Stopped, Interrupted -> false
        }

    // This phone's turn is not over. What it did last is none until it did something.
    data class Working(val latest: Worded?) : Standing

    data object WorkingElsewhere : Standing

    data object Whole : Standing

    // It ended before all was said.
    data object CutShort : Standing

    data object Declined : Standing

    data object Failed : Standing

    data object Stopped : Standing

    data object Interrupted : Standing
}

// One thing that Coach did for an answer, and what came of it where there is something to say.
interface ReadStep {
    @Composable
    fun title(): String

    @Composable
    fun detail(dates: Dates): String?
}

// Every conversation as they stood when they were read, the one last spoken in first. They never change, and a window of
// them comes from memory.
interface Conversations {
    // Whether every conversation is here. Until it is, nobody can say that there is none.
    val isWhole: Boolean

    val count: Int

    // So many of the first ones belong to what the person has open. The others stand apart from them.
    val current: Int

    // Fewer than `size` where the list ends, and none where one of them cannot be read.
    fun window(first: Int, size: Int): List<ConversationRow>?

    fun place(conversation: String): Int?
}

// None is said in one that has only just begun.
data class ConversationRow(
    val id: String,
    val title: String,
    val lastSaidAt: Instant?,
    val comesTo: ComesTo,
    // Where a product has more than one thing to talk about.
    val about: Worded? = null,
    // What is deleted with it and still waits on the person.
    val goesWithIt: Worded? = null,
)

// What a conversation came to, by the first of these that holds.
sealed interface ComesTo {
    data object Answering : ComesTo

    data object Interrupted : ComesTo

    data object Stopped : ComesTo

    // Something is typed there and not sent.
    data object Draft : ComesTo

    // What the last answer made, or what became of it.
    data class Made(val what: Worded) : ComesTo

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
