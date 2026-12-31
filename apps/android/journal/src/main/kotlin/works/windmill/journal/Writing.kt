package works.windmill.journal

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

// The words of the page being written, from the letter to the store. It outlives the screen, and lives on the main thread.
class Writing(tonight: Tonight, private val pages: Pages, private val scope: CoroutineScope) {
    // The page last put into the field from outside: at once, or the next letter would be typed over words it never had.
    var given by mutableStateOf(tonight.page)
        private set

    // Whether an empty page says how to begin. It goes for good with the first word.
    var offersHint by mutableStateOf(tonight.offersHint)
        private set

    var firstOpen by mutableStateOf(if (tonight.isFirstOpen) FirstOpen.NoteStands else FirstOpen.Over)
        private set

    // Whether nobody had written in this journal, and whether somebody has here since.
    private var isFirst = tonight.isFirstOpen
    var hasKeptFirst by mutableStateOf(false)
        private set

    // A note may also come later, and then it finds a page that a finger may be on its way to.
    val openedWithNote = tonight.isFirstOpen

    // Why the words are not kept, until a save of them is made.
    var trouble by mutableStateOf(fullness(tonight.page.words))
        private set

    var words = tonight.page.words
        private set

    // The text these words were typed over, always one that the field itself has held.
    private var over = tonight.page.words
    private var composing = false

    // Until the person comes to write, the page may still learn that nobody has written in this journal.
    private var isUntouched = true

    // The newest page from outside that the field could not take yet.
    private var waiting: DayPage? = null

    private var field: Field? = null
    private var saving: Job? = null
    private var dueAfterSaving = false
    private var pause: Job? = null
    private var limit: Job? = null

    private val unsaved get() = words != over

    interface Field {
        fun put(words: String)
    }

    fun shownIn(field: Field) {
        this.field = field
    }

    fun leftBy(field: Field) {
        if (this.field === field) this.field = null
    }

    // It is known only once all of the account is here, which may be after the page was opened.
    fun invited(tonight: Tonight) {
        if (!isUntouched || words.isNotEmpty()) return

        if (tonight.offersHint) offersHint = true
        if (tonight.isFirstOpen) {
            isFirst = true
            firstOpen = FirstOpen.NoteStands
        }
    }

    // The person has come to write, which lifts the note, and has gone again.
    fun began() {
        isUntouched = false
        if (firstOpen == FirstOpen.NoteStands) firstOpen = FirstOpen.Written
    }

    fun ended() {
        firstOpen = FirstOpen.Over
    }

    // Only a change that makes the page longer is refused, so one that is too long can still be shortened.
    fun admits(next: String): Boolean {
        val bytes = utf8Bytes(next)

        return bytes <= pages.maxBytes || bytes <= utf8Bytes(words)
    }

    // `composing`: the keyboard is still at work on a word, and a text set from outside would take it away.
    fun typed(next: String, composing: Boolean) {
        val changed = next != words
        words = next
        if (next.isNotBlank()) offersHint = false
        this.composing = composing

        if (!unsaved) {
            stopWaitingToSave()
            trouble = fullness(words)
        }
        if (unsaved && changed) {
            pause?.cancel()
            pause = saveAfter(PAUSE)
            limit = limit ?: saveAfter(LIMIT)
        }
        takeWaiting()
    }

    fun arrived(page: DayPage) {
        waiting = page
        takeWaiting()
    }

    // The store has changed by itself. The day on the page stays, and so does one that waits for it.
    fun readAgain(read: (LocalDate) -> String) {
        val awaited = waiting
        val day = (awaited ?: given).day
        if (awaited == null && read(day) == over) return

        arrived(DayPage(day, read(day)))
    }

    // Whether all that was typed is kept, so that another may write on.
    suspend fun handsOver(): Boolean {
        save()
        while (true) (saving ?: break).join()

        return !unsaved
    }

    // At once: the keyboard left, the app goes to the back, or a person asked to try again.
    fun save() {
        if (!unsaved) return
        if (saving != null) {
            dueAfterSaving = true
            return
        }

        stopWaitingToSave()
        val day = given.day
        val sent = words
        saving = scope.launch {
            val saved = pages.save(day, wellFormed(sent), wellFormed(over))
            saving = null
            finish(DayPage(day, sent), saved)
        }
    }

    private fun finish(sent: DayPage, saved: Saved) {
        when (saved) {
            is Saved.Made -> {
                over = sent.words
                trouble = null
                if (isFirst && sent.words.isNotBlank()) hasKeptFirst = true
                // Whatever waited for this day was read before the save, and lacks it.
                if (waiting == null || waiting?.day == sent.day) waiting = DayPage(sent.day, saved.words)
            }
            Saved.Full -> trouble = Trouble.PageFull.takeIf { unsaved }
            Saved.NotWritten -> trouble = Trouble.NotWritten.takeIf { unsaved }
        }

        val due = dueAfterSaving
        dueAfterSaving = false
        if (due) save()
        takeWaiting()
    }

    private fun takeWaiting() {
        val page = waiting ?: return
        if (unsaved || saving != null || composing) return

        waiting = null
        words = page.words
        over = page.words
        if (page.words.isNotBlank()) offersHint = false
        trouble = fullness(page.words)
        given = page
        field?.put(page.words)
    }

    // Words that the account refused stay on their page, which can be longer with them than any that is saved.
    private fun fullness(words: String) = Trouble.PageFull.takeIf { utf8Bytes(words) > pages.maxBytes }

    private fun saveAfter(wait: Duration) = scope.launch {
        delay(wait)
        save()
    }

    private fun stopWaitingToSave() {
        pause?.cancel()
        limit?.cancel()
        pause = null
        limit = null
    }

    // The note of a journal that nobody has written in, and the room it keeps until the first writing ends.
    enum class FirstOpen { NoteStands, Written, Over }

    // Two that the journal knows and no save tells. `NotRead`: another device may have written since, and the page does not
    // show it. `NotBackedUp`: the words are kept here, and the account did not take them.
    enum class Trouble { PageFull, NotWritten, NotRead, NotBackedUp }

    private companion object {
        val PAUSE = 600.milliseconds
        val LIMIT = 3.seconds
    }
}
