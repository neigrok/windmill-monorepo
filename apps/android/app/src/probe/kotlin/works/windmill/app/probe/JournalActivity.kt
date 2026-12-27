package works.windmill.app.probe

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
import works.windmill.journal.Deletion
import works.windmill.journal.EarlierPages
import works.windmill.journal.JournalPage
import works.windmill.journal.Pages
import works.windmill.journal.Saved
import works.windmill.journal.Tonight
import works.windmill.journal.Writing

// The journal's page over a journal that Rust holds in memory, until there is a store. What the cable asks for while it
// is open: words from another phone, as `elsewhere`, so many letters on the clipboard, as `copied`, and that no page can be
// deleted, as `keeps`. Opened as `first`, the journal is one that nobody has written in.
class JournalActivity : ComponentActivity() {
    private val held: Held by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!intent.getBooleanExtra("first", false)) held.fill()
        enableEdgeToEdge()
        setContent {
            WindmillTheme(Palette.Journal) {
                JournalPage(held.writing, held.deletion, held.earlier, window) { IconButton(R.drawable.book_2, "Journal", {}) }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        held.keepsPages = intent.getBooleanExtra("keeps", false)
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

        private val pages = Kept()

        var keepsPages = false
        var earlier by mutableStateOf(readEarlier())
            private set

        val writing by lazy { Writing(readTonight(), pages, viewModelScope) }
        val deletion = Deletion(pages, viewModelScope)

        fun fill() {
            if (earlier.count > 0) return

            for (nights in EARLIER downTo 1L) {
                journal.save(LocalDate.parse(today).minusDays(nights).toString(), "Small task $nights", over = "")
            }
            earlier = readEarlier()
        }

        private fun readEarlier(): EarlierPages = Earlier(checkNotNull(journal.earlier(today)))

        private fun readTonight(): Tonight {
            val tonight = checkNotNull(journal.tonight(today))
            val page = DayPage(LocalDate.parse(tonight.page.day), tonight.page.words)

            return Tonight(page, tonight.offersPlaceholder, tonight.isFirstOpen)
        }

        fun writeElsewhere(words: String) {
            val held = checkNotNull(journal.tonight(today)).page.words
            val joined = checkNotNull(journal.save(today, "$held $words".trim(), over = held))
            writing.arrived(DayPage(LocalDate.parse(today), joined))
        }

        private inner class Kept : Pages {
            override val maxBytes = journal.maxBytes().toInt()

            override suspend fun save(day: LocalDate, words: String, over: String): Saved {
                val saved = withContext(Dispatchers.Default) { journal.save(day.toString(), words, over) }
                return if (saved == null) Saved.Full else Saved.Made(saved)
            }

            override suspend fun delete(day: LocalDate): Boolean {
                val isDeleted = !keepsPages && withContext(Dispatchers.Default) { journal.delete(day.toString()) }
                if (isDeleted) earlier = readEarlier()
                return isDeleted
            }
        }
    }

    private class Earlier(private val pages: ProbePages) : EarlierPages {
        override val count = pages.count().toInt()

        override fun page(at: Int): DayPage {
            val page = pages.window(first = at.toUInt(), count = 1u).single()
            return DayPage(LocalDate.parse(page.day), page.words)
        }
    }

    private companion object {
        const val EARLIER = 30L
        const val ZONE_TABLES = "/apex/com.android.tzdata/etc/tz/tzdata"
    }
}
