package works.windmill.journal

import java.time.LocalDate

data class DayPage(val day: LocalDate, val words: String)

// The page to write on as a journal opens, and what the room says beside it while nothing is written. `isFirstOpen` is a
// journal that nobody has written in, and the note comes with it once on a phone.
data class Tonight(val page: DayPage, val offersHint: Boolean, val isFirstOpen: Boolean, val showsNote: Boolean)

// The written pages before tonight, oldest first. It never changes, so a list that reads it shows one moment.
interface EarlierPages {
    val count: Int

    fun page(at: Int): DayPage
}

// Where the page of a day stands among them, or none where nothing was written then.
fun EarlierPages.indexOf(day: LocalDate): Int? {
    val days = object : AbstractList<LocalDate>() {
        override val size = count

        override fun get(index: Int) = page(index).day
    }

    return days.binarySearch(day).takeIf { it >= 0 }
}

// Where a person's words are kept. `over` is the text they were typed over, so words from elsewhere can be joined to them.
interface Pages {
    val maxBytes: Int

    suspend fun save(day: LocalDate, words: String, over: String): Saved

    // Whether the day is empty now. What it held cannot be brought back.
    suspend fun delete(day: LocalDate): Boolean
}

sealed interface Saved {
    // The day's words as they are kept now, which hold what another device wrote too.
    data class Made(val words: String) : Saved

    // Joined with another device's words the page is longer than a page may be.
    data object Full : Saved

    data object NotWritten : Saved
}
