package works.windmill.journal

import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class WritingTest {
    private val tonight = LocalDate.of(2026, 10, 4)
    private val tomorrow = LocalDate.of(2026, 10, 5)
    private val pages = HeldPages()

    // Each save waits until the test answers it.
    private class HeldPages : Pages {
        class Asked(val day: LocalDate, val words: String, val over: String, val answer: CompletableDeferred<Saved>)

        val asked = mutableListOf<Asked>()
        val texts get() = asked.map { "${it.day.dayOfMonth}: ${it.over} -> ${it.words}" }
        override val maxBytes = 20

        override suspend fun save(day: LocalDate, words: String, over: String): Saved {
            val answer = CompletableDeferred<Saved>()
            asked.add(Asked(day, words, over, answer))

            return answer.await()
        }

        override suspend fun delete(day: LocalDate) = true
    }

    private fun TestScope.writing(words: String = "", isFirstOpen: Boolean = false) =
        Writing(Tonight(DayPage(tonight, words), offersHint = true, isFirstOpen, showsNote = isFirstOpen), pages, backgroundScope)

    private fun TestScope.answer(saved: Saved) {
        pages.asked.last().answer.complete(saved)
        runCurrent()
    }

    private fun TestScope.pass(ms: Long) {
        advanceTimeBy(ms)
        runCurrent()
    }

    @Test
    fun `words are saved 600 ms after the last letter`() = runTest {
        val writing = writing()

        writing.typed("B", composing = true)
        pass(500)
        writing.typed("Bi", composing = true)
        pass(599)
        assertEquals(emptyList<String>(), pages.texts)

        pass(1)
        assertEquals(listOf("4:  -> Bi"), pages.texts)
    }

    @Test
    fun `a person who never pauses is saved 3 s after the first unsaved letter`() = runTest {
        val writing = writing()

        for (letter in 1..10) {
            writing.typed("a".repeat(letter), composing = false)
            pass(299)
        }
        assertEquals(emptyList<String>(), pages.texts)

        pass(10)
        assertEquals(listOf("4:  -> ${"a".repeat(10)}"), pages.texts)
    }

    @Test
    fun `one save runs at a time, and what was typed meanwhile goes over what was sent`() = runTest {
        val writing = writing()
        writing.typed("Big", composing = false)
        writing.save()
        runCurrent()

        writing.typed("Big task", composing = false)
        writing.save()
        runCurrent()
        assertEquals(listOf("4:  -> Big"), pages.texts)

        answer(Saved.Made("Big"))
        assertEquals(listOf("4:  -> Big", "4: Big -> Big task"), pages.texts)
    }

    @Test
    fun `a save that failed leaves the words, and the next one carries them all`() = runTest {
        val writing = writing()
        writing.typed("Big", composing = false)
        writing.save()
        runCurrent()
        answer(Saved.NotWritten)
        assertEquals(Writing.Trouble.NotWritten, writing.trouble)
        assertEquals("Big", writing.words)

        writing.typed("Big task", composing = false)
        pass(600)
        assertEquals(listOf("4:  -> Big", "4:  -> Big task"), pages.texts)

        answer(Saved.Made("Big task"))
        assertNull(writing.trouble)
    }

    @Test
    fun `words that failed to save stay as they are, whatever comes from outside, until another try keeps them`() = runTest {
        val writing = writing()
        writing.typed("Big task", composing = false)
        writing.save()
        runCurrent()
        answer(Saved.NotWritten)

        writing.arrived(DayPage(tonight, "Small task"))
        writing.arrived(DayPage(tomorrow, ""))
        assertEquals("Big task", writing.words)
        assertEquals(tonight, writing.given.day)

        writing.save()
        runCurrent()
        answer(Saved.Made("Big task"))
        assertEquals(listOf("4:  -> Big task", "4:  -> Big task"), pages.texts)
        assertNull(writing.trouble)
    }

    @Test
    fun `nothing is in trouble once the words that could not be saved are taken back`() = runTest {
        val writing = writing("Big")
        writing.typed("Big task", composing = false)
        writing.save()
        runCurrent()
        answer(Saved.Full)
        assertEquals(Writing.Trouble.PageFull, writing.trouble)

        writing.typed("Big", composing = false)
        assertNull(writing.trouble)

        writing.typed("Big task", composing = false)
        writing.save()
        runCurrent()
        writing.typed("Big", composing = false)
        answer(Saved.NotWritten)
        assertNull(writing.trouble)
    }

    @Test
    fun `words from another phone wait until a person's own are saved, and the ones read before the save are dropped`() = runTest {
        val writing = writing("Big")
        writing.typed("Big task", composing = false)
        writing.arrived(DayPage(tonight, "Big, read before the save"))
        assertEquals("Big", writing.given.words)

        writing.save()
        runCurrent()
        answer(Saved.Made("Big task and a small one"))
        assertEquals(DayPage(tonight, "Big task and a small one"), writing.given)
        assertEquals("Big task and a small one", writing.words)
    }

    @Test
    fun `a field whose page is as it was in the store is left alone`() = runTest {
        val writing = writing("Big task")
        val put = mutableListOf<String>()
        val field = object : Writing.Field {
            override fun put(words: String) {
                put.add(words)
            }
        }
        writing.shownIn(field)

        writing.readAgain { "Big task" }
        assertEquals(emptyList<String>(), put)

        writing.readAgain { "Small task" }
        assertEquals(listOf("Small task"), put)
    }

    @Test
    fun `the next day waits for the words being written, however often the store changes meanwhile`() = runTest {
        val writing = writing()
        writing.typed("Big task", composing = false)
        writing.arrived(DayPage(tomorrow, ""))
        writing.readAgain { day -> if (day == tomorrow) "Small task" else "" }
        assertEquals("Big task", writing.words)

        writing.save()
        runCurrent()
        answer(Saved.Made("Big task"))
        assertEquals(listOf("4:  -> Big task"), pages.texts)
        assertEquals(DayPage(tomorrow, "Small task"), writing.given)
    }

    @Test
    fun `a change from outside that was taken back before the field could take it is not shown`() = runTest {
        val writing = writing("Big task")
        writing.typed("Big task and mine", composing = false)
        writing.readAgain { "Small task" }
        writing.readAgain { "Big task" }

        writing.typed("Big task", composing = false)
        assertEquals("Big task", writing.words)
        assertEquals(DayPage(tonight, "Big task"), writing.given)
    }

    @Test
    fun `the field has a page from outside before the next letter can be typed`() = runTest {
        val writing = writing("Big")
        val put = mutableListOf<String>()
        val field = object : Writing.Field {
            override fun put(words: String) {
                put.add(words)
            }
        }
        writing.shownIn(field)
        writing.arrived(DayPage(tonight, "Big task"))
        assertEquals(listOf("Big task"), put)

        writing.leftBy(field)
        writing.arrived(DayPage(tonight, "Small task"))
        assertEquals(listOf("Big task"), put)
    }

    @Test
    fun `letters typed during a save go over the words sent and not over the joined page`() = runTest {
        val writing = writing()
        writing.typed("Big", composing = false)
        writing.save()
        runCurrent()
        writing.typed("Big task", composing = false)
        answer(Saved.Made("Small, Big"))
        assertEquals("Big task", writing.words)

        pass(600)
        assertEquals("4: Big -> Big task", pages.texts.last())
    }

    @Test
    fun `a word the keyboard is at work on is never replaced`() = runTest {
        val writing = writing("Big")
        writing.typed("Big", composing = true)
        writing.arrived(DayPage(tonight, "Big task"))
        assertEquals("Big", writing.words)

        writing.typed("Big", composing = false)
        assertEquals("Big task", writing.words)
    }

    @Test
    fun `at midnight the words are kept on the day they were typed, and only then the new day opens`() = runTest {
        val writing = writing()
        writing.typed("Late", composing = false)
        writing.arrived(DayPage(tomorrow, ""))
        assertEquals(tonight, writing.given.day)

        pass(600)
        answer(Saved.Made("Late"))
        assertEquals(listOf("4:  -> Late"), pages.texts)
        assertEquals(DayPage(tomorrow, ""), writing.given)
    }

    @Test
    fun `letters taken back before a save ask for none`() = runTest {
        val writing = writing("Big")
        writing.typed("Bigg", composing = false)
        writing.typed("Big", composing = false)

        pass(5_000)
        assertEquals(emptyList<String>(), pages.texts)
    }

    @Test
    fun `a full page takes no more, and one past the bound can still be shortened`() = runTest {
        val full = writing("é".repeat(10))
        assertFalse(full.admits("é".repeat(10) + "a"))
        assertTrue(full.admits("é".repeat(9) + "aa"))

        val tooLong = writing("é".repeat(12))
        assertTrue(tooLong.admits("é".repeat(11)))
        assertTrue(tooLong.admits("a" + "é".repeat(11)))
        assertFalse(tooLong.admits("é".repeat(12) + "a"))
    }

    @Test
    fun `a page that is too long with refused words says that it is full until it was made shorter`() = runTest {
        val writing = writing("Big task")
        val both = "Big task and small task"
        writing.arrived(DayPage(tonight, both))
        assertEquals(Writing.Trouble.PageFull, writing.trouble)
        assertEquals(Writing.Trouble.PageFull, writing(both).trouble)

        writing.typed("Big task and small", composing = false)
        writing.typed(both, composing = false)
        assertEquals(Writing.Trouble.PageFull, writing.trouble)

        writing.typed("Big task, small task", composing = false)
        writing.save()
        runCurrent()
        assertEquals(listOf("4: $both -> Big task, small task"), pages.texts)
        answer(Saved.Made("Big task, small task"))
        assertNull(writing.trouble)
    }

    @Test
    fun `half an emoji is mended in what is sent and stays as it is in the field`() = runTest {
        val writing = writing()
        val half = "ok \uD83D"
        writing.typed(half, composing = false)
        writing.save()
        runCurrent()

        assertEquals("ok \uFFFD", pages.asked.single().words)
        answer(Saved.NotWritten)
        assertEquals(half, writing.words)
        assertEquals("ok \uD83D\uDE00", wellFormed("ok \uD83D\uDE00"))
        assertEquals(listOf(1, 2, 3, 4, 3), listOf("a", "é", "ক", "\uD83D\uDE00", "\uD83D").map(::utf8Bytes))
    }

    @Test
    fun `the first run's note is lifted once, and its room goes when the first writing ends`() = runTest {
        val writing = writing(isFirstOpen = true)
        assertEquals(Writing.FirstOpen.NoteStands, writing.firstOpen)

        writing.began()
        assertEquals(Writing.FirstOpen.Written, writing.firstOpen)

        writing.ended()
        writing.began()
        assertEquals(Writing.FirstOpen.Over, writing.firstOpen)
    }

    @Test
    fun `a page opened before the account was here is invited later, unless somebody has come to it by then`() = runTest {
        val first = Tonight(DayPage(tonight, ""), offersHint = true, isFirstOpen = true, showsNote = true)
        val unknown = first.copy(offersHint = false, isFirstOpen = false, showsNote = false)
        val invitation = { writing: Writing -> Pair(writing.offersHint, writing.firstOpen) }

        val untouched = Writing(unknown, pages, backgroundScope)
        untouched.invited(first)
        untouched.invited(unknown)
        assertEquals(Pair(true, Writing.FirstOpen.NoteStands), invitation(untouched))

        val left = Writing(unknown, pages, backgroundScope)
        left.began()
        left.ended()
        left.invited(first)
        assertEquals(Pair(false, Writing.FirstOpen.Over), invitation(left))

        val written = Writing(unknown.copy(page = DayPage(tonight, "Big task")), pages, backgroundScope)
        written.invited(first)
        assertEquals(Pair(false, Writing.FirstOpen.Over), invitation(written))
    }

    @Test
    fun `the hint outlasts a blank and goes for good with the first word`() = runTest {
        val writing = writing()

        writing.typed(" ", composing = false)
        assertTrue(writing.offersHint)

        writing.typed("Big task", composing = false)
        writing.typed("", composing = false)
        assertFalse(writing.offersHint)
    }
}
