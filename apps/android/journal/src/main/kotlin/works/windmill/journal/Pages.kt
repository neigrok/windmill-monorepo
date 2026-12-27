package works.windmill.journal

import java.time.LocalDate

data class DayPage(val day: LocalDate, val words: String)

// The written pages before tonight, oldest first. It never changes, so a list that reads it shows one moment.
interface EarlierPages {
    val count: Int

    fun page(at: Int): DayPage
}

// Where a person's words are kept. `over` is the text they were typed over, so words from elsewhere can be joined to them.
interface Pages {
    val maxBytes: Int

    suspend fun save(day: LocalDate, words: String, over: String): Saved
}

sealed interface Saved {
    // The day's words as they are kept now, which hold what another device wrote too.
    data class Made(val words: String) : Saved

    // Joined with another device's words the page is longer than a page may be.
    data object Full : Saved

    data object NotWritten : Saved
}
