package works.windmill.coach.field

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.coach.AskedPicture
import works.windmill.coach.KeptPicture

// What is typed and chosen for Coach in one conversation, as it stood when its field was opened.
interface QuestionField {
    val text: String
    val picture: KeptPicture?

    // Whether it is kept now, in the place of all that was kept before. Nothing typed and no picture empties the field.
    suspend fun keep(text: String, picture: AskedPicture?): Boolean
}

// What stands over the words of a question, and the picture that is kept with them. It is the person's own, so it is never
// printed.
sealed interface TypedPhoto {
    val asked: AskedPicture?

    data object None : TypedPhoto {
        override val asked = null
    }

    // The one before it stays kept until this one is ready.
    class Preparing(val before: TypedPhoto) : TypedPhoto {
        override val asked get() = before.asked
    }

    // Without its bytes this phone has it no more.
    class Here(override val asked: AskedPicture, val bytes: ByteArray?) : TypedPhoto
}

enum class QuestionFault { NotKept, NoPhoto, NoApp }

// A question from its first letter until it is sent. It is kept as it is typed and outlives the screen, so what was on its
// way as the screen went still comes to it, and to no other conversation. It lives on the main thread.
@Stable
class TypedQuestion(private val scope: CoroutineScope, private val ask: suspend () -> QuestionField?) {
    enum class Stands { Waiting, Unread, Here, Leaving }

    val words = TextFieldState()

    var photo by mutableStateOf<TypedPhoto>(TypedPhoto.None)
        private set
    var stands by mutableStateOf(Stands.Waiting)
        private set

    // What went wrong last, until something goes well.
    var fault by mutableStateOf<QuestionFault?>(null)
        private set

    private class Kept(val text: String, val photo: String?)

    // None until it was read, and none again where the one before it takes nothing more: the next write asks for it then.
    private var field: QuestionField? = null
    private var kept = Kept(text = "", photo = null)
    private val turns = Mutex()
    private var opening: Job? = null

    val isEmpty: Boolean get() = words.text.isBlank() && photo == TypedPhoto.None

    fun readAgain() {
        if (stands != Stands.Unread) return

        stands = Stands.Waiting
        opening = null
        open()
    }

    // Read once, by whoever comes to it first.
    private fun open(): Job = opening ?: read().also { opening = it }

    private fun read() = scope.launch {
        val opened = ask()
        if (opened == null) {
            stands = Stands.Unread
            return@launch
        }

        show(opened)
        stands = Stands.Here
    }

    // What is on the screen already is left there, and the cursor with it.
    private fun show(opened: QuestionField) {
        take(opened)

        if (!words.text.contentEquals(opened.text)) words.setTextAndPlaceCursorAtEnd(opened.text)
        showPhoto(opened)
    }

    private fun showPhoto(opened: QuestionField) {
        if (photo.asked?.id != opened.picture?.id) {
            photo = opened.picture?.let { TypedPhoto.Here(AskedPicture.Kept(it.id), it.bytes) } ?: TypedPhoto.None
        }
    }

    private fun take(opened: QuestionField) {
        field = opened
        kept = Kept(opened.text, opened.picture?.id)
    }

    // Keeps every letter for as long as somebody looks, and the last ones after that.
    suspend fun keepAsTyped() {
        open().join()

        try {
            snapshotFlow { words.text.toString() }.collect { keep() }
        } finally {
            keep()
        }
    }

    // Over what is there already, with the cursor after all of it.
    fun putAbove(brought: String) {
        val typed = words.text.toString()
        words.setTextAndPlaceCursorAtEnd(if (typed.isBlank()) brought else "$brought\n$typed")
    }

    // The photo before it stays where the new one is none.
    fun choose(prepared: suspend () -> AskedPicture.Chosen?) {
        scope.launch {
            open().join()
            val before = photo
            val hasRoom = stands == Stands.Here && before !is TypedPhoto.Preparing
            if (hasRoom) {
                fault = null
                photo = TypedPhoto.Preparing(before)
            }

            // It is read in any case, for what was only lent goes with that.
            val ready = prepared()
            if (!hasRoom) return@launch

            if (ready == null) {
                photo = before
                fault = QuestionFault.NoPhoto
                return@launch
            }

            photo = TypedPhoto.Here(ready, ready.original)
            keep()
        }
    }

    fun removePhoto() {
        fault = null
        photo = TypedPhoto.None
        keep()
    }

    fun noAppFor() {
        fault = QuestionFault.NoApp
    }

    // What is sent is read from what is kept, so nothing goes before all of it is. `sent` answers whether it has left the
    // field, and until then nothing can be typed there.
    fun send(sent: suspend () -> Boolean) {
        scope.launch {
            turns.withLock {
                if (stands != Stands.Here || isEmpty || !write()) return@withLock

                stands = Stands.Leaving
                if (sent()) {
                    kept = Kept(text = "", photo = null)
                    words.clearText()
                    photo = TypedPhoto.None
                }
                stands = Stands.Here
            }
        }
    }

    // Something may come to a field by itself: a question that was not taken, or what was typed about a step that is gone.
    // It never goes over words of now. Where letters come while it is read, it goes on after them.
    suspend fun readWhereKept() = turns.withLock {
        if (stands != Stands.Here || !isKept || photo is TypedPhoto.Preparing) return@withLock

        val before = kept.text
        val opened = ask() ?: return@withLock
        if (words.text.contentEquals(before)) return@withLock show(opened)

        val come = opened.text.removePrefix(before).trim()
        take(opened)
        showPhoto(opened)
        if (come.isNotEmpty()) words.edit { append(" $come") }
        write()
    }

    // Somebody has signed in. What was typed before is theirs now, and what was opened for the phone alone takes no more of
    // it. Words that are not kept yet stay, and are kept there.
    suspend fun followSignIn() {
        open().join()

        turns.withLock {
            if (stands != Stands.Here) return@withLock

            val opened = ask()
            when {
                opened == null -> if (isKept) stands = Stands.Unread else field = null
                isKept -> show(opened)
                else -> {
                    take(opened)
                    write()
                }
            }
        }
    }

    private val isKept get() = words.text.toString() == kept.text && photo.asked?.id == kept.photo

    private fun keep() {
        scope.launch { turns.withLock { write() } }
    }

    // One write after another, and each of what stands there by then, so many letters at once are written once. The bytes of
    // a photo go along the first time.
    private suspend fun write(): Boolean {
        if (stands != Stands.Here) return false

        val field = field ?: ask()?.also(::take)
        val text = words.text.toString()
        val asked = photo.asked
        val picture = asked?.let { if (it.id == kept.photo) AskedPicture.Kept(it.id) else it }

        val isWritten = field != null && (isKept || field.keep(text, picture))
        if (isWritten) {
            kept = Kept(text, asked?.id)
            if (fault == QuestionFault.NotKept) fault = null
        } else {
            fault = QuestionFault.NotKept
        }
        return isWritten
    }
}
