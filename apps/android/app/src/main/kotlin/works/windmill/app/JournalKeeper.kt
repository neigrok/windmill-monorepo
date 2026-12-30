package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.journal.DayPage
import works.windmill.journal.Deletion
import works.windmill.journal.EarlierPages
import works.windmill.journal.Pages
import works.windmill.journal.Saved
import works.windmill.journal.Tonight
import works.windmill.journal.Writing

// Where the journal is kept, and which day it is there.
interface JournalStore {
    suspend fun today(): LocalDate

    // None where it could not be read.
    suspend fun read(): JournalMoment?
}

// The journal as it stood when it was read. After a write another one is read.
interface JournalMoment {
    // An account would keep these pages, and nobody has sent that offer away.
    val offersKeep: Boolean

    // The days with words that the account did not take, so this phone alone keeps them.
    val refusedDays: Set<LocalDate>

    fun tonight(today: LocalDate): Tonight

    fun earlier(before: LocalDate): EarlierPages

    fun words(day: LocalDate): String

    suspend fun save(day: LocalDate, words: String, over: String): WriteEnd

    suspend fun delete(day: LocalDate): WriteEnd

    suspend fun declineKeep()
}

enum class WriteEnd { Written, StoodAlready, TooLong, NotWritten, NotKnown }

// The journal while the app lives: read as a person comes to it, after each write and as the store changes by itself. It
// outlives every screen, so what was being saved as the last one went is saved.
class JournalKeeper(private val store: JournalStore, private val scope: CoroutineScope, maxBytes: () -> Int) {
    private var moment by mutableStateOf<JournalMoment?>(null)

    // None until the journal is read for the first time.
    var open by mutableStateOf<Open?>(null)
        private set

    // It could not be read, and nothing of it is there to show.
    var isShut by mutableStateOf(false)
        private set

    val offersKeep get() = moment?.offersKeep == true

    inner class Open(tonight: Tonight) {
        val writing = Writing(tonight, pages, scope)
        val deletion = Deletion(pages, scope)

        // Before the day on the page, which goes on past midnight for as long as it is written.
        val earlier: EarlierPages by derivedStateOf { checkNotNull(moment).earlier(writing.given.day) }

        val refusedDays: Set<LocalDate> by derivedStateOf { checkNotNull(moment).refusedDays }
    }

    private val pages = object : Pages {
        override val maxBytes by lazy(maxBytes)

        override suspend fun save(day: LocalDate, words: String, over: String): Saved {
            return when (checkNotNull(moment).save(day, words, over)) {
                WriteEnd.Written -> Saved.Made(if (read()) checkNotNull(moment).words(day) else words)
                WriteEnd.StoodAlready -> Saved.Made(checkNotNull(moment).words(day))
                WriteEnd.TooLong -> Saved.Full
                WriteEnd.NotWritten -> Saved.NotWritten
                WriteEnd.NotKnown -> {
                    val isThere = read() && checkNotNull(moment).words(day) == words
                    if (isThere) Saved.Made(words) else Saved.NotWritten
                }
            }
        }

        override suspend fun delete(day: LocalDate): Boolean {
            return when (checkNotNull(moment).delete(day)) {
                WriteEnd.Written, WriteEnd.StoodAlready -> {
                    read()
                    true
                }
                WriteEnd.TooLong, WriteEnd.NotWritten -> false
                WriteEnd.NotKnown -> read() && checkNotNull(moment).words(day).isBlank()
            }
        }
    }

    // A person has come to the journal, or asks for it once more.
    fun look() {
        scope.launch {
            val today = store.today()
            isShut = !read() && open == null
            val tonight = moment?.tonight(today) ?: return@launch

            val open = open
            if (open == null) {
                this@JournalKeeper.open = Open(tonight)
            } else {
                open.writing.arrived(DayPage(today, tonight.page.words))
                open.writing.invited(tonight)
            }
        }
    }

    fun declineKeep() {
        val declined = moment ?: return
        scope.launch {
            declined.declineKeep()
            read()
        }
    }

    // The store has changed by itself, which matters once anybody has come to the journal.
    suspend fun readAgain() {
        if (moment == null || !read()) return

        val writing = open?.writing ?: return
        val now = checkNotNull(moment)
        writing.readAgain(now::words)
        writing.invited(now.tonight(writing.given.day))
    }

    private suspend fun read(): Boolean {
        val read = store.read() ?: return false
        moment = read

        return true
    }
}
