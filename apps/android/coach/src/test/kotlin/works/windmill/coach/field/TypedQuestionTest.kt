package works.windmill.coach.field

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.text.TextRange
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.coach.AskedPicture
import works.windmill.coach.FieldFake
import works.windmill.coach.KeptPicture

@OptIn(ExperimentalCoroutinesApi::class)
class TypedQuestionTest {
    private val field = FieldFake()

    private fun photo(id: String) = AskedPicture.Chosen(id, "image/png", byteArrayOf(1), byteArrayOf(2))

    private fun TestScope.type(question: TypedQuestion, words: String) {
        question.words.setTextAndPlaceCursorAtEnd(words)
        Snapshot.sendApplyNotifications()
        runCurrent()
    }

    @Test
    fun `what is typed is kept, once for all that came while it was being written, and the last of it after nobody looks`() = runTest {
        field.text = "Big"
        val question = TypedQuestion(backgroundScope) { field }
        val sight = launch { question.keepAsTyped() }
        runCurrent()
        assertEquals("Big", question.words.text)

        field.slowly.lock()
        type(question, "Big g")
        type(question, "Big go")
        type(question, "Big goal")
        field.slowly.unlock()
        runCurrent()
        assertEquals(listOf("Big g", "Big goal"), field.writings)

        question.words.setTextAndPlaceCursorAtEnd("Big goals")
        sight.cancel()
        runCurrent()
        assertEquals(listOf("Big g", "Big goal", "Big goals"), field.writings)
    }

    // Its bytes go with it once. Until a new one is ready the one before it stays kept beside the words.
    @Test
    fun `a photo is kept with the words, and one that is none leaves the one before it`() = runTest {
        val question = TypedQuestion(backgroundScope) { field }
        backgroundScope.launch { question.keepAsTyped() }

        question.choose { photo("big") }
        runCurrent()
        type(question, "Big goal")

        val ready = CompletableDeferred<AskedPicture.Chosen?>()
        question.choose { ready.await() }
        runCurrent()
        type(question, "Bigger goal")
        ready.complete(null)
        runCurrent()

        assertEquals(QuestionFault.NoPhoto, question.fault)
        assertEquals("big", (question.photo as TypedPhoto.Here).asked.id)

        question.choose { photo("small") }
        runCurrent()
        assertEquals(null, question.fault)

        question.removePhoto()
        runCurrent()
        val writings = listOf(" + Chosen big", "Big goal + Kept big", "Bigger goal + Kept big", "Bigger goal + Chosen small", "Bigger goal")
        assertEquals(writings, field.writings)
    }

    // Android may have ended the app under the camera, and then the photo is back before the field is read.
    @Test
    fun `a photo waits for the field to be read, and one that comes while it is prepared is read and let go`() = runTest {
        val opened = CompletableDeferred<QuestionField>()
        val ready = CompletableDeferred<Unit>()
        val question = TypedQuestion(backgroundScope) { opened.await() }
        val read = mutableListOf<String>()

        question.choose {
            read += "big"
            ready.await()
            photo("big")
        }
        question.choose { photo("small").also { read += it.id } }
        runCurrent()
        assertEquals(emptyList<String>(), read)

        field.text = "Big goal"
        opened.complete(field)
        runCurrent()
        assertEquals(listOf("big", "small"), read)

        ready.complete(Unit)
        runCurrent()
        assertEquals("Big goal", question.words.text)
        assertEquals(listOf("Big goal + Chosen big"), field.writings)
    }

    @Test
    fun `what is not kept is said until it is, and nothing is sent before`() = runTest {
        field.picture = KeptPicture("big", bytes = null)
        val question = TypedQuestion(backgroundScope) { field }
        backgroundScope.launch { question.keepAsTyped() }
        runCurrent()
        var sent = 0

        field.writes = false
        type(question, "Big goal")
        question.send { (++sent) > 0 }
        runCurrent()
        assertEquals(QuestionFault.NotKept to 0, question.fault to sent)

        field.writes = true
        question.send { (++sent) > 0 }
        runCurrent()
        assertEquals(null to 1, question.fault to sent)
        assertEquals(listOf("Big goal + Kept big"), field.writings)
    }

    @Test
    fun `a question leaves its field once it was taken and one that was not stays, and an empty field sends nothing`() = runTest {
        val question = TypedQuestion(backgroundScope) { field }
        backgroundScope.launch { question.keepAsTyped() }
        runCurrent()
        val taken = CompletableDeferred<Boolean>()
        var sent = 0

        question.send { (++sent) > 0 }
        runCurrent()
        type(question, "Big goal")
        question.send { (++sent) == 0 }
        runCurrent()
        assertEquals("Big goal" to 1, question.words.text.toString() to sent)

        question.send {
            sent += 1
            taken.await()
        }
        question.send { (++sent) > 0 }
        runCurrent()
        assertEquals(TypedQuestion.Stands.Leaving, question.stands)

        taken.complete(true)
        runCurrent()
        assertEquals("" to 2, question.words.text.toString() to sent)
        assertEquals(TypedQuestion.Stands.Here, question.stands)
    }

    @Test
    fun `what comes to a field by itself is read into it, and never over words that are not kept yet`() = runTest {
        val question = TypedQuestion(backgroundScope) { field }
        backgroundScope.launch { question.keepAsTyped() }
        type(question, "Big goal")
        question.send { true }
        runCurrent()

        field.text = "Big goal"
        question.readWhereKept()
        assertEquals("Big goal", question.words.text.toString())

        field.text = "Big goal Small goal"
        question.readWhereKept()
        assertEquals("Big goal Small goal", question.words.text.toString())

        field.writes = false
        type(question, "Next goal")
        question.readWhereKept()
        assertEquals("Next goal", question.words.text.toString())
    }

    @Test
    fun `what comes to a field while its person types goes on after their words, with its photo`() = runTest {
        val slowly = Mutex()
        val question = TypedQuestion(backgroundScope) { slowly.withLock { field } }
        backgroundScope.launch { question.keepAsTyped() }
        runCurrent()
        type(question, "Big")

        slowly.lock()
        val reading = launch { question.readWhereKept() }
        runCurrent()
        type(question, "Big goal")
        field.text = "Big Small goal"
        field.picture = KeptPicture("small", bytes = null)
        slowly.unlock()
        reading.join()

        assertEquals("Big goal Small goal" to "small", question.words.text.toString() to question.photo.asked?.id)
        assertEquals("Big goal Small goal + Kept small", field.writings.last())
    }

    // The gym's file takes nothing under the phone's name once it is an account's.
    @Test
    fun `whoever signs in goes on typing in the field that they opened before, and what was not kept yet stays there`() = runTest {
        var opened: FieldFake? = field
        val question = TypedQuestion(backgroundScope) { opened }
        backgroundScope.launch { question.keepAsTyped() }
        runCurrent()
        type(question, "Big goal")

        question.words.edit { placeCursorBeforeCharAt(3) }
        val theirs = FieldFake(text = "Big goal")
        field.writes = false
        opened = theirs
        question.followSignIn()
        assertEquals("Big goal" to TextRange(3), question.words.text to question.words.selection)
        type(question, "Big goals")
        assertEquals(listOf("Big goal") to listOf("Big goals"), field.writings to theirs.writings)

        // Their own question stands first, and the phone's waits for the field.
        opened = FieldFake(text = "Small goal")
        question.followSignIn()
        assertEquals("Small goal", question.words.text)

        val later = FieldFake(text = "Small goal")
        opened?.writes = false
        type(question, "Small goals")
        opened = later
        question.followSignIn()
        assertEquals("Small goals" to null, question.words.text to question.fault)
        assertEquals(listOf("Small goals"), later.writings)
    }

    // As where the phone's disk does not answer at that moment.
    @Test
    fun `a field that cannot be read as somebody signs in is asked for again, by whoever looks or by the next letter`() = runTest {
        var opened: FieldFake? = field
        val question = TypedQuestion(backgroundScope) { opened }
        backgroundScope.launch { question.keepAsTyped() }
        question.choose { photo("big") }
        runCurrent()

        field.writes = false
        type(question, "Big goal")
        opened = null
        question.followSignIn()
        type(question, "Big goals")
        assertEquals(TypedQuestion.Stands.Here to QuestionFault.NotKept, question.stands to question.fault)

        val theirs = FieldFake()
        opened = theirs
        type(question, "Big goals?")
        assertEquals("Big goals?" to null, question.words.text to question.fault)
        assertEquals(listOf("Big goals? + Chosen big"), theirs.writings)

        opened = null
        question.followSignIn()
        type(question, "")
        assertEquals(TypedQuestion.Stands.Unread to 1, question.stands to theirs.writings.size)
    }

    @Test
    fun `a photo that is being prepared as somebody signs in stays on its way, and is kept in their field`() = runTest {
        val ready = CompletableDeferred<AskedPicture.Chosen?>()
        val theirs = FieldFake()
        var opened = field
        val question = TypedQuestion(backgroundScope) { opened }
        backgroundScope.launch { question.keepAsTyped() }
        question.choose { ready.await() }
        runCurrent()

        opened = theirs
        question.followSignIn()
        assertEquals(true, question.photo is TypedPhoto.Preparing)

        ready.complete(photo("big"))
        runCurrent()
        assertEquals(emptyList<String>() to listOf(" + Chosen big"), field.writings to theirs.writings)
    }

    @Test
    fun `a field that could not be read keeps nothing over what is there, and is read again`() = runTest {
        field.text = "Big goal"
        var reads = false
        val question = TypedQuestion(backgroundScope) { field.takeIf { reads } }
        backgroundScope.launch { question.keepAsTyped() }
        runCurrent()
        assertEquals(TypedQuestion.Stands.Unread, question.stands)
        assertEquals(emptyList<String>(), field.writings)

        reads = true
        question.readAgain()
        runCurrent()
        assertEquals(TypedQuestion.Stands.Here, question.stands)

        type(question, "Bigger goal")
        assertEquals(listOf("Bigger goal"), field.writings)
    }
}
