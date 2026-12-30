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
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.time.LocalDate
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.JournalKeeper
import works.windmill.app.JournalMoment
import works.windmill.app.JournalStore
import works.windmill.app.KeptJournal
import works.windmill.app.PhoneDevice
import works.windmill.app.StoredJournal
import works.windmill.app.WindmillApplication
import works.windmill.app.WriteEnd
import works.windmill.core.Device
import works.windmill.core.maxPageBytes
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.Echo
import works.windmill.journal.EchoOrigin
import works.windmill.journal.EchoStep
import works.windmill.journal.Echoes
import works.windmill.journal.LookingBack
import works.windmill.journal.Verdict

// The journal's page over a store of its own, begun anew at each start but one opened as `stays`, and filled with a month
// of pages but where it is opened as `first`. What the cable asks for while it is open: words from another phone, as
// `elsewhere`, words on the clipboard, as `copies`, or so many letters, as `copied`, and that no page can be deleted, as
// `keeps`. Tonight has echoes once something is written.
class JournalActivity : ComponentActivity() {
    private val held: Held by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        held.begin(isFirst = intent.getBooleanExtra("first", false), stays = intent.getBooleanExtra("stays", false))
        enableEdgeToEdge()
        setContent {
            WindmillTheme(Palette.Journal) {
                KeptJournal(held.journal, held.lookingBack, window, onKeep = {}) { IconButton(R.drawable.book_2, "Journal", {}) }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        held.keepsPages = intent.getBooleanExtra("keeps", false)
        intent.getStringExtra("elsewhere")?.let(held::writeElsewhere)

        val copied = intent.getStringExtra("copies") ?: "a".repeat(intent.getIntExtra("copied", 0))
        if (copied.isNotEmpty()) {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", copied))
        }
    }

    class Held(application: android.app.Application) : AndroidViewModel(application) {
        private val folder = application.filesDir.resolve("probe_journal")
        private val failures = (application as WindmillApplication).failures
        private val phone = PhoneDevice({ Device(PhoneDevice.start(application, folder, folder)) }, failures::send)
        private val store = Filled(StoredJournal(phone))
        private var hasBegun = false

        val journal = JournalKeeper(store, MainScope(), onWords = { }) { maxPageBytes().toInt() }
        val lookingBack = LookingBack(Played(), MainScope())
        var keepsPages = false

        fun begin(isFirst: Boolean, stays: Boolean) {
            if (hasBegun) return

            hasBegun = true
            if (!stays) folder.deleteRecursively()
            folder.mkdirs()
            store.pages = if (isFirst || stays) 0 else EARLIER
        }

        fun writeElsewhere(words: String) {
            viewModelScope.launch {
                val today = store.today()
                val moment = checkNotNull(store.read())
                moment.save(today, "${moment.words(today)} $words".trim(), over = moment.words(today))
                journal.look()
            }
        }

        // As if a service had found three of the nights in what is written tonight, and one more after the journal was
        // open for a while. While no page can be deleted, it takes no answer either.
        private inner class Played : Echoes {
            private var nights by mutableStateOf(listOf(1L, 3L, 8L))
            private var isUseful by mutableStateOf(false)
            private var isFirst = true

            override var arrivedOn by mutableStateOf<LocalDate?>(null)
                private set

            override fun on(day: LocalDate): List<Echo> {
                val tonight = journal.open?.writing?.given?.takeIf { it.day == day && it.words.isNotBlank() } ?: return emptyList()

                return nights.map { ago ->
                    val words = "Small task $ago"
                    Echo(tonight.day.minusDays(ago), words, words.indices, EchoOrigin.entries[(ago % 3).toInt()], isUseful)
                }
            }

            override fun arrivalSeen() {
                arrivedOn = null
            }

            override suspend fun watch() {
                delay(20.seconds)
                if (nights.size != 3) return

                nights = nights + 20L
                arrivedOn = journal.open?.writing?.given?.day
            }

            override suspend fun areFirst() = isFirst.also { isFirst = false }

            override suspend fun answer(day: LocalDate, verdict: Verdict): Boolean {
                delay(1.seconds)
                if (keepsPages) return false

                when (verdict) {
                    Verdict.Useful -> isUseful = true
                    Verdict.NotUseful -> nights = emptyList()
                }
                return true
            }

            override suspend fun followed(echo: Echo, from: LocalDate) = Unit

            override fun tell(step: EchoStep) = Unit
        }

        // The pages that a person would have written on the nights before, in by the first reading.
        private inner class Filled(private val store: JournalStore) : JournalStore by store {
            var pages = 0L

            override suspend fun read(): JournalMoment? {
                for (nights in pages downTo 1) {
                    store.read()?.save(store.today().minusDays(nights), "Small task $nights", over = "")
                }
                pages = 0

                return store.read()?.let(::Kept)
            }
        }

        private inner class Kept(private val moment: JournalMoment) : JournalMoment by moment {
            override suspend fun delete(day: LocalDate): WriteEnd {
                return if (keepsPages) WriteEnd.NotWritten else moment.delete(day)
            }
        }
    }

    private companion object {
        const val EARLIER = 30L
    }
}
