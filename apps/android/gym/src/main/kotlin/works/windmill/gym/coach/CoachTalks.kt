package works.windmill.gym.coach

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.time.LocalDate
import works.windmill.gym.coach.field.QuestionField

// All that was said with Coach as it stands now, and the work on it, which outlives the screen.
class Coach(val talks: Talks, val work: CoachWork, val calls: CoachCalls = CoachCalls())

// What was said at one moment. A newer moment is another one of these. Each reading is none where it could not be read.
interface Talks {
    val today: LocalDate

    // One that is gone is read, and has no title.
    suspend fun conversation(id: String): Conversation?

    suspend fun conversations(): Conversations?

    suspend fun proposals(): Proposals?

    suspend fun notes(): Notes?

    // A picture of a message.
    suspend fun sentPicture(id: String): SentPicture
}

// Where conversations are kept. By the time it answers, what it made is in the newest moment.
interface TalkStore {
    // Whether it is gone now. What Coach proposed in it stays.
    suspend fun delete(conversation: String): Boolean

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

    // What is typed in a conversation, or in the one that its question will begin, where none is named.
    suspend fun question(conversation: String?): QuestionField?

    // The most bytes a question may have.
    val questionBytes: Int

    // Whether Coach speaks first, in a gym that nobody has used yet.
    suspend fun offersSetup(): Boolean

    // The person begins without Coach.
    suspend fun keepSetupAnswered()

    // Reads once more what could not be read.
    suspend fun readAgain()
}

// What became of something that was asked.
sealed interface Ended<out R> {
    data object Done : Ended<Nothing>

    // Nothing is written, and asking again may help.
    data object NotWritten : Ended<Nothing>

    data class Refused<R>(val why: R) : Ended<R>
}

internal sealed interface Read<out T> {
    data object Waiting : Read<Nothing>

    data object Unread : Read<Nothing>

    data class Told<T>(val value: T) : Read<T>
}

internal val <T> Read<T>.told: T? get() = (this as? Read.Told)?.value

// Reads `what` anew in each newer moment while somebody looks at it, and each time it has grown since. Until that has come
// the reading before it stays in sight, and one reading waits for the other.
@Composable
internal fun <T : Any> read(talks: Talks, what: Any?, isInSight: Boolean, growth: Int? = null, ask: suspend Talks.() -> T?): Read<T> {
    var read by remember(what) { mutableStateOf<Read<T>>(Read.Waiting) }
    val newestGrowth by rememberUpdatedState(growth)

    LaunchedEffect(talks, what, isInSight) {
        if (!isInSight) return@LaunchedEffect

        snapshotFlow { newestGrowth }.collect { read = talks.ask()?.let { Read.Told(it) } ?: Read.Unread }
    }
    return read
}
