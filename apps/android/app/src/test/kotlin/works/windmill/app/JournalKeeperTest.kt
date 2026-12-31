package works.windmill.app

import java.time.LocalDate
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.HeldEchoes
import works.windmill.journal.DayPage
import works.windmill.journal.EarlierPages
import works.windmill.journal.Echo
import works.windmill.journal.Tonight
import works.windmill.journal.Writing

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalCoroutinesApi::class)
class JournalKeeperTest {
    private val store = Store()

    // The day on the page, each time that it said something else.
    private val changed = mutableListOf<LocalDate>()

    // Pages in memory, and a write that ends as the test says, whether it wrote or not.
    private class Store : JournalStore {
        val pages = sortedMapOf<LocalDate, String>()
        var today: LocalDate = LocalDate.of(2026, 10, 4)
        var opens = true
        var writes = true
        var end = WriteEnd.Written
        var offersKeep = true
        var refusedDays = emptySet<LocalDate>()
        var reads = 0
            private set

        override suspend fun today() = today

        override suspend fun read(): JournalMoment? {
            reads++
            return if (opens) Moment(pages.toSortedMap(), offersKeep) else null
        }

        override suspend fun keepNoteShown() = Unit

        inner class Moment(private val held: Map<LocalDate, String>, override val offersKeep: Boolean) : JournalMoment {
            override val refusedDays = this@Store.refusedDays

            override fun tonight(today: LocalDate) =
                Tonight(DayPage(today, words(today)), offersHint = false, isFirstOpen = false, showsNote = false)

            override fun earlier(before: LocalDate) = object : EarlierPages {
                private val days = held.filterKeys { it < before }.map { (day, words) -> DayPage(day, words) }
                override val count = days.size

                override fun page(at: Int) = days[at]
            }

            override fun words(day: LocalDate) = held[day].orEmpty()

            override fun noEchoes() = null

            override fun echoes(day: LocalDate, known: HeldEchoes) = emptyList<Echo>()

            override suspend fun save(day: LocalDate, words: String, over: String): WriteEnd {
                if (writes) pages[day] = words
                return end
            }

            override suspend fun delete(day: LocalDate): WriteEnd {
                if (writes) pages.remove(day)
                return end
            }

            override suspend fun declineKeep() {
                this@Store.offersKeep = false
            }
        }
    }

    private fun TestScope.keeper() = JournalKeeper(store, backgroundScope, changed::add) { 100 }.also { look(it) }

    private fun TestScope.look(keeper: JournalKeeper) {
        keeper.look()
        runCurrent()
    }

    private fun TestScope.save(writing: Writing, words: String) {
        writing.typed(words, composing = false)
        writing.save()
        runCurrent()
    }

    private val JournalKeeper.Open.earlierWords get() = List(earlier.count) { earlier.page(it).words }

    @Test
    fun `a page that another phone wrote on is shown, and words being typed are kept until they are saved`() = runTest {
        val today = store.today
        store.pages[today] = "Big task"
        val keeper = keeper()
        val writing = checkNotNull(keeper.open).writing

        store.pages[today] = "Big task, done"
        store.pages[today.minusDays(1)] = "Small task"
        keeper.readAgain()
        assertEquals("Big task, done", writing.words)
        assertEquals(listOf("Small task"), keeper.open?.earlierWords)

        writing.typed("Big task, done well", composing = false)
        store.pages[today] = "Another task"
        keeper.readAgain()
        assertEquals("Big task, done well", writing.words)

        store.today = today.plusDays(1)
        writing.save()
        runCurrent()
        store.pages[today] = "Third task"
        keeper.readAgain()
        assertEquals(DayPage(today, "Third task"), writing.given)
    }

    @Test
    fun `new words on the page are told of whoever wrote them, and an emptied page is not`() = runTest {
        val today = store.today
        val keeper = keeper()
        val writing = checkNotNull(keeper.open).writing

        save(writing, "Big task")
        keeper.readAgain()
        store.pages[today.minusDays(1)] = "Small task"
        keeper.readAgain()
        assertEquals(listOf(today), changed)

        store.pages[today] = "Big task, done"
        keeper.readAgain()
        save(writing, "")
        assertEquals(listOf(today, today), changed)
    }

    @Test
    fun `an offer that was declined is gone from the page at once`() = runTest {
        val keeper = keeper()
        assertEquals(true, keeper.offersKeep)

        keeper.declineKeep()
        runCurrent()

        assertEquals(false, keeper.offersKeep)
    }

    @Test
    fun `the days whose words the account refused are known as the journal is read again and after a save`() = runTest {
        val keeper = keeper()
        val open = checkNotNull(keeper.open)
        assertEquals(emptySet<LocalDate>(), open.refusedDays)

        store.refusedDays = setOf(store.today)
        keeper.readAgain()
        assertEquals(setOf(store.today), open.refusedDays)

        store.refusedDays = emptySet()
        save(open.writing, "Big task")
        assertEquals(emptySet<LocalDate>(), open.refusedDays)
    }

    @Test
    fun `a journal nobody has come to is not read as its store changes`() = runTest {
        val keeper = JournalKeeper(store, backgroundScope, changed::add) { 100 }

        keeper.readAgain()

        assertNull(keeper.open)
        assertEquals(0, store.reads)
    }

    @Test
    fun `a journal that could not be read is opened when a person asks again`() = runTest {
        store.opens = false
        val keeper = keeper()
        assertTrue(keeper.isShut)
        assertNull(keeper.open)

        store.opens = true
        look(keeper)
        assertFalse(keeper.isShut)
        assertEquals(DayPage(store.today, ""), keeper.open?.writing?.given)
    }

    @Test
    fun `a journal that could not be read again stands as it was and is behind until it is read`() = runTest {
        store.pages[store.today] = "Big task"
        val keeper = keeper()
        assertFalse(keeper.isBehind)

        store.opens = false
        store.pages[store.today] = "Big task, done"
        keeper.readAgain()
        assertEquals(true to false, keeper.isBehind to keeper.isShut)
        assertEquals("Big task", keeper.open?.writing?.words)

        store.opens = true
        look(keeper)
        assertFalse(keeper.isBehind)
        assertEquals("Big task, done", keeper.open?.writing?.words)
    }

    @Test
    fun `a write whose end is not known is taken for what the journal shows`() = runTest {
        val writing = checkNotNull(keeper().open).writing
        store.end = WriteEnd.NotKnown

        save(writing, "Big task")
        assertNull(writing.trouble)

        store.writes = false
        save(writing, "Big task done")
        assertEquals(Writing.Trouble.NotWritten, writing.trouble)
        assertEquals("Big task done", writing.words)
    }

    @Test
    fun `the page goes to the next day when a person comes back and not while they write`() = runTest {
        val keeper = keeper()
        val open = checkNotNull(keeper.open)
        val evening = store.today

        store.today = evening.plusDays(1)
        save(open.writing, "Big task")
        assertEquals(DayPage(evening, "Big task"), open.writing.given)
        assertEquals(emptyList<String>(), open.earlierWords)

        look(keeper)
        assertEquals(DayPage(store.today, ""), open.writing.given)
        assertEquals(listOf("Big task"), open.earlierWords)
    }

    @Test
    fun `a deleted page leaves the earlier ones, and one that could not be deleted stays`() = runTest {
        val yesterday = store.today.minusDays(1)
        store.pages[yesterday] = "Small task"
        val open = checkNotNull(keeper().open)

        store.writes = false
        store.end = WriteEnd.NotWritten
        open.deletion.ask(yesterday)
        open.deletion.confirm()
        runCurrent()
        assertTrue(open.deletion.hasFailed)
        assertEquals(listOf("Small task"), open.earlierWords)

        store.writes = true
        store.end = WriteEnd.Written
        open.deletion.ask(yesterday)
        open.deletion.confirm()
        runCurrent()
        assertFalse(open.deletion.hasFailed)
        assertEquals(emptyList<String>(), open.earlierWords)
    }
}
