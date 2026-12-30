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

// What was said at one moment. A newer moment is another one of these. Each reading is none where it could not be read.
interface Talks<out P : AnswerPart> {
    val today: LocalDate

    // One that is gone is read, and has no title.
    suspend fun conversation(id: String): Conversation<P>?

    suspend fun conversations(): Conversations?

    // A picture of a message.
    suspend fun sentPicture(id: String): SentPicture
}

// Where the conversations of a product are kept. By the time it answers, what it made is in the newest moment.
interface TalkStore {
    // Whether it is gone now. What Coach proposed in it stays.
    suspend fun delete(conversation: String): Boolean

    // What is typed in a conversation, or in the one that its question will begin, where none is named.
    suspend fun question(conversation: String?): QuestionField?

    // The most bytes a question may have.
    val questionBytes: Int

    // Reads once more what could not be read.
    suspend fun readAgain()
}

sealed interface Read<out T> {
    data object Waiting : Read<Nothing>

    data object Unread : Read<Nothing>

    data class Told<T>(val value: T) : Read<T>
}

val <T> Read<T>.told: T? get() = (this as? Read.Told)?.value

// Reads `what` anew in each newer moment while somebody looks at it, and each time it has grown since. Until that has come
// the reading before it stays in sight, and one reading waits for the other.
@Composable
fun <M : Any, T : Any> read(moment: M, what: Any?, isInSight: Boolean, growth: Int? = null, ask: suspend M.() -> T?): Read<T> {
    var read by remember(what) { mutableStateOf<Read<T>>(Read.Waiting) }
    val newestGrowth by rememberUpdatedState(growth)

    LaunchedEffect(moment, what, isInSight) {
        if (!isInSight) return@LaunchedEffect

        snapshotFlow { newestGrowth }.collect { read = moment.ask()?.let { Read.Told(it) } ?: Read.Unread }
    }
    return read
}
