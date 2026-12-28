package works.windmill.gym.coach

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.ByteArrayOutputStream
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

class TalkFake(
    override val title: String?,
    private val messages: List<Message>,
    override val isWhole: Boolean = true,
    private val steps: Map<String, List<ReadStep>> = emptyMap(),
) : Conversation {
    override val count = messages.size

    override fun window(first: Int, size: Int) = messages.drop(first).take(size)

    override fun place(message: String) = messages.indexOfFirst { it.id == message }.takeIf { it >= 0 }

    override suspend fun steps(answer: String) = steps[answer]

    fun with(message: Message) = TalkFake(title, messages.filter { it.id != message.id } + message, isWhole, steps)
}

// Conversations in memory, the one last spoken in first.
class TalksFake(rows: List<ConversationRow> = emptyList(), talks: Map<String, TalkFake> = emptyMap(), isWhole: Boolean = true) : TalkStore {
    private var rows = rows
    private var kept = talks
    private var isWhole = isWhole

    var talks by mutableStateOf<Talks>(Shown(rows, kept, isWhole))
        private set

    var deletes = true

    // A deletion waits here for as long as it is held.
    val slowly = Mutex()
    var reads = true
        set(value) {
            field = value
            show()
        }

    val pictures = mutableMapOf<String, ByteArray>()

    private fun show() {
        talks = Shown(rows, kept, isWhole)
    }

    fun tell(conversation: String, message: Message) {
        val before = kept[conversation] ?: TalkFake("Big talk", emptyList())
        kept = kept + (conversation to before.with(message))
        show()
    }

    override suspend fun delete(conversation: String): Boolean {
        slowly.withLock {}
        if (!deletes) return false

        rows = rows.filter { it.id != conversation }
        kept = kept - conversation
        show()
        return true
    }

    override suspend fun readAgain() {
        reads = true
    }

    private inner class Shown(
        private val rows: List<ConversationRow>,
        private val kept: Map<String, TalkFake>,
        private val isWhole: Boolean,
    ) : Talks {
        override val today: LocalDate = LocalDate.parse("2030-06-15")

        override suspend fun conversation(id: String): Conversation? {
            if (!reads) return null
            return kept[id] ?: TalkFake(title = null, emptyList(), isWhole)
        }

        override suspend fun conversations(): Conversations? {
            if (!reads) return null
            return RowsFake(rows, isWhole)
        }

        override suspend fun sentPicture(id: String): SentPicture = pictures[id]?.let(SentPicture::Here) ?: SentPicture.Elsewhere
    }
}

private class RowsFake(private val rows: List<ConversationRow>, override val isWhole: Boolean) : Conversations {
    override val count = rows.size
    override val hasUnsent = false

    override fun window(first: Int, size: Int) = rows.drop(first).take(size)

    override fun place(conversation: String) = rows.indexOfFirst { it.id == conversation }.takeIf { it >= 0 }
}

// By the clock on the wall, wherever this runs.
private fun moment(at: String) = LocalDateTime.parse(at).atZone(ZoneId.systemDefault()).toInstant()

fun question(id: String, text: String, at: String, vararg pictures: String) =
    Message.Question(id, text, moment(at), pictures.toList())

fun answer(
    id: String,
    text: String,
    at: String,
    standing: Standing = Standing.Whole,
    read: ReadLine? = null,
    made: List<Made> = emptyList(),
    needsAccount: Boolean = false,
) = Message.Answer(id, text, moment(at), standing, read, made, needsAccount)

// A plain picture, wider than it is high, with a lighter lower half.
fun pictureBytes(): ByteArray {
    val picture = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888)
    for (y in 0 until 300) {
        for (x in 0 until 400) picture.setPixel(x, y, if (y < 150) Color.rgb(60, 90, 120) else Color.rgb(180, 200, 210))
    }

    return ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}
