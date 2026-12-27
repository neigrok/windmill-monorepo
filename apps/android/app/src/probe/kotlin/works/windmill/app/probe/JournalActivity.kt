package works.windmill.app.probe

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import java.time.LocalDate
import java.util.TimeZone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import works.windmill.core.ProbeJournal
import works.windmill.core.ProbePages
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.DayPage
import works.windmill.journal.EarlierPages
import works.windmill.journal.JournalPage
import works.windmill.journal.Pages
import works.windmill.journal.Saved
import works.windmill.journal.Writing

// The journal's page over a journal that Rust holds in memory, until there is a store. What the cable asks for while it
// is open: words from another phone, as `elsewhere`, and so many letters on the clipboard, as `copied`.
class JournalActivity : ComponentActivity() {
    private val held: Held by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            WindmillTheme(Palette.Journal) {
                JournalPage(held.writing, held.earlier, window) { IconButton(R.drawable.book_2, "Journal", {}) }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra("elsewhere")?.let(held::writeElsewhere)

        val copied = intent.getIntExtra("copied", 0)
        if (copied > 0) {
            val letters = ClipData.newPlainText("", "a".repeat(copied))
            getSystemService(ClipboardManager::class.java).setPrimaryClip(letters)
        }
    }

    class Held : ViewModel() {
        private val journal = ProbeJournal()
        private val today = checkNotNull(
            journal.today(ZONE_TABLES, TimeZone.getDefault().id, System.currentTimeMillis()),
        ) { "the phone's zone tables could not be read" }

        init {
            for (nights in EARLIER downTo 1L) {
                journal.save(LocalDate.parse(today).minusDays(nights).toString(), "Small task $nights", over = "")
            }
        }

        val earlier: EarlierPages = Earlier(checkNotNull(journal.earlier(today)))
        val writing = Writing(DayPage(LocalDate.parse(today), words = ""), Kept(journal), viewModelScope)

        fun writeElsewhere(words: String) {
            val held = checkNotNull(journal.tonight(today)).words
            val joined = checkNotNull(journal.save(today, "$held $words".trim(), over = held))
            writing.arrived(DayPage(LocalDate.parse(today), joined))
        }
    }

    private class Earlier(private val pages: ProbePages) : EarlierPages {
        override val count = pages.count().toInt()

        override fun page(at: Int): DayPage {
            val page = pages.window(first = at.toUInt(), count = 1u).single()
            return DayPage(LocalDate.parse(page.day), page.words)
        }
    }

    private class Kept(private val journal: ProbeJournal) : Pages {
        override val maxBytes = journal.maxBytes().toInt()

        override suspend fun save(day: LocalDate, words: String, over: String): Saved {
            val saved = withContext(Dispatchers.Default) { journal.save(day.toString(), words, over) }
            return if (saved == null) Saved.Full else Saved.Made(saved)
        }
    }

    private companion object {
        const val EARLIER = 30L
        const val ZONE_TABLES = "/apex/com.android.tzdata/etc/tz/tzdata"
    }
}
