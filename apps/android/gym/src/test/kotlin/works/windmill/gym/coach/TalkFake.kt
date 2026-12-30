package works.windmill.gym.coach

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import java.io.ByteArrayOutputStream
import java.time.LocalDateTime
import java.time.ZoneId
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.gym.coach.field.QuestionField

class TalkFake<P : AnswerPart>(
    override val title: String?,
    private val messages: List<Message<P>>,
    override val isWhole: Boolean = true,
    private val steps: Map<String, List<ReadStep>> = emptyMap(),
) : Conversation<P> {
    override val count = messages.size

    override fun window(first: Int, size: Int) = messages.drop(first).take(size)

    override fun place(message: String) = messages.indexOfFirst { it.id == message }.takeIf { it >= 0 }

    override suspend fun steps(answer: String) = steps[answer]

    fun with(message: Message<P>) = TalkFake(title, messages.filter { it.id != message.id } + message, isWhole, steps)

    fun withParts(change: (P) -> P) = TalkFake(
        title,
        messages.map { message ->
            when (message) {
                is Message.Question -> message
                is Message.Answer -> message.copy(parts = message.parts.map(change))
            }
        },
        isWhole,
        steps,
    )
}

class RowsFake(private val rows: List<ConversationRow>, override val isWhole: Boolean) : Conversations {
    override val count = rows.size
    override val hasUnsent = false

    override fun window(first: Int, size: Int) = rows.drop(first).take(size)

    override fun place(conversation: String) = rows.indexOfFirst { it.id == conversation }.takeIf { it >= 0 }
}

class FieldFake(override var text: String = "", override var picture: KeptPicture? = null) : QuestionField {
    var writes = true
    val slowly = Mutex()
    val writings = mutableListOf<String>()

    override suspend fun keep(text: String, picture: AskedPicture?): Boolean {
        slowly.withLock {}
        if (!writes) return false

        this.text = text
        this.picture = when (picture) {
            null -> null
            is AskedPicture.Kept -> this.picture?.also { check(it.id == picture.id) }
            is AskedPicture.Chosen -> KeptPicture(picture.id, picture.original)
        }
        writings += listOfNotNull(text, picture?.let { "${it::class.simpleName} ${it.id}" }).joinToString(" + ")
        return true
    }
}

// By the clock on the wall, wherever this runs.
fun moment(at: String) = LocalDateTime.parse(at).atZone(ZoneId.systemDefault()).toInstant()

fun question(id: String, text: String, at: String, vararg pictures: String) =
    Message.Question(id, text, moment(at), pictures.toList())

fun <P : AnswerPart> answered(
    id: String,
    text: String,
    at: String,
    standing: Standing = Standing.Whole,
    read: Worded? = null,
    parts: List<P> = emptyList(),
    needsAccount: Boolean = false,
) = Message.Answer(id, text, moment(at), standing, read, parts, needsAccount)

// A plain picture, wider than it is high, with a lighter lower half.
fun pictureBytes(): ByteArray {
    val picture = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888)
    for (y in 0 until 300) {
        for (x in 0 until 400) picture.setPixel(x, y, if (y < 150) Color.rgb(60, 90, 120) else Color.rgb(180, 200, 210))
    }

    return ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}
