package works.windmill.roadmap.kept

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

// How long the words rest before the store keeps them.
val KEPT_AFTER = 1.seconds

// One text of a step, edited where it stands. While nobody has typed in it, it follows what stands.
@Stable
class EditedText {
    val field = TextFieldState()

    var over by mutableStateOf("")
        private set

    val text get() = field.text.toString()

    // None while it says what it was opened on.
    val typed get() = Typed(text, over).takeIf { it.text != it.over }

    fun write(words: Typed) {
        over = words.over
        if (text != words.text) field.setTextAndPlaceCursorAtEnd(words.text)
    }

    fun follow(stands: String) {
        if (typed == null) write(Typed(stands, stands)) else if (text.trim() == stands) over = text
    }

    fun letGo() = write(Typed(over, over))

    // What was sent is saved now. Whatever was typed since is typed over it.
    fun saved(sent: Typed?) {
        if (sent != null) over = sent.text
    }
}

// What a person writes on the page of one step, from the first letter until it is saved or let go. It outlives the page, and
// the store keeps its words for when the app does not. It lives on the main thread.
@Stable
class StepEdit(
    private val roadmap: String,
    private val step: String,
    private val store: RoadmapStore,
    private val scope: CoroutineScope,
) {
    // The roadmap as its page last had it, for whose person the words are kept.
    private var shown: OpenRoadmap? = null

    // The step as it was last read. It stays when the step is gone, for the words typed on it to be seen.
    var page by mutableStateOf<StepPage?>(null)
        private set

    var isGone by mutableStateOf(false)
        private set

    val name = EditedText()
    val description = EditedText()
    val note = EditedText()

    // The one line of the card that is being written.
    val line = EditedText()

    var target by mutableStateOf<LineTarget>(LineTarget.NewSubtask)
        private set

    // Lines that could not be saved while the next one was being typed, the first one first. Each comes back once the field is
    // free.
    private var waiting by mutableStateOf<List<TypedLine>>(emptyList())

    // What a new link's line comes to, or none while that is no address.
    private var address by mutableStateOf<TypedAddress?>(null)

    var isSaving by mutableStateOf(false)
        private set

    // The last save came to nothing, and the words are still here.
    var isUnsaved by mutableStateOf(false)
        private set

    // What the store keeps, or none where that is not known.
    private var kept: StepWords? = null
    private var resting: Job? = null
    private var isOver = false

    val words get() = StepWords(name.typed, description.typed, note.typed, line.typed?.let { TypedLine(target, it) }, waiting)

    // Something to save or to let go of. A line that is only opened to be renamed is, too.
    val isChanged get() = !words.isEmpty || target != LineTarget.NewSubtask

    // Words that stand nowhere else and that took a while to find, or that are not all in sight.
    val asksBeforeLettingGo get() = description.typed != null || note.typed != null || waiting.isNotEmpty()

    // What stands by now in the place of the name typed over, where that is something else.
    val nameNow get() = page?.step?.row?.title.takeIf { name.typed != null && it.orEmpty() != name.over }

    val lineNow get() = lineStands(target)?.takeIf { line.typed != null && it != line.over }

    // Whether a note that stands would be left without a word.
    val deletesNote get() = note.typed != null && note.text.isBlank() && page?.beside?.note.orEmpty().isNotEmpty()

    val isLineReady get() = when (target) {
        LineTarget.NewSubtask, is LineTarget.OfSubtask -> line.text.isNotBlank()
        LineTarget.NewLink -> address != null
        is LineTarget.OfOwnLink -> true
    }

    val isReady get() = name.text.isNotBlank() && (line.typed == null || isLineReady)

    // The roadmap was read anew. The page has none to follow once its step is gone.
    suspend fun follow(roadmap: OpenRoadmap) {
        val now = roadmap.page(step)
        shown = roadmap
        follow(now)
    }

    private fun follow(now: StepPage?) {
        isGone = now == null
        if (now == null) return

        val isFirst = page == null
        page = now
        name.follow(now.step.row.title.orEmpty())
        description.follow(now.description)
        note.follow(now.beside.note)
        if (isFirst) takeKept(now.unsaved)
    }

    // The words that an earlier visit left, or an app that has ended since.
    private fun takeKept(unsaved: StepWords) {
        kept = unsaved
        unsaved.name?.let(name::write)
        unsaved.description?.let(description::write)
        unsaved.note?.let(note::write)
        waiting = unsaved.waiting
        unsaved.line?.let(::write)
        bringBack()
    }

    private fun write(line: TypedLine) {
        target = line.target
        this.line.write(line.words)
        if (line.target == LineTarget.NewLink) readAddress(line.words.text)
    }

    // The first line that waits, where the field is free for it.
    private fun bringBack() {
        val first = waiting.firstOrNull() ?: return
        if (line.typed != null || target != LineTarget.NewSubtask) return

        waiting = waiting.drop(1)
        write(first)
        isUnsaved = true
    }

    // Hears the fields for as long as they are shown.
    suspend fun listen() = coroutineScope {
        for (field in listOf(name, description, note)) {
            launch { snapshotFlow { field.text }.drop(1).collect { typed() } }
        }
        launch {
            var before = line.text
            snapshotFlow { line.text }.drop(1).collect {
                lineTyped(before, it)
                before = it
            }
        }
    }

    // A field has changed, by a key or by this edit itself. Its words are kept once they rest.
    private fun typed() {
        resting?.cancel()
        if (words == kept) return

        resting = scope.launch {
            delay(KEPT_AFTER)
            keep()
        }
    }

    // An address that comes whole, as a copied one does, makes the line of a new subtask a link's.
    private fun lineTyped(before: String, now: String) {
        typed()
        when (target) {
            LineTarget.NewSubtask -> if (now.length > before.length + 1) scope.launch { turnToLink(now) }
            LineTarget.NewLink -> readAddress(now)
            is LineTarget.OfSubtask, is LineTarget.OfOwnLink -> Unit
        }
    }

    private suspend fun turnToLink(pasted: String) {
        val read = store.address(pasted)?.takeIf { it.isWhole } ?: return
        if (target != LineTarget.NewSubtask || line.text != pasted) return

        target = LineTarget.NewLink
        address = read
    }

    private fun readAddress(typed: String) {
        address = null
        scope.launch {
            val read = store.address(typed)
            if (target == LineTarget.NewLink && line.text == typed) address = read
        }
    }

    // At once: the page is left, or the app is.
    fun keep() {
        resting?.cancel()
        val roadmap = shown ?: return
        val words = words
        // What a save leaves is known once it has ended, and its words are kept until then.
        if (isOver || isSaving || words == kept) return

        kept = words
        scope.launch {
            if (store.keep(roadmap, step, words) !is Ended.Made) kept = null
        }
    }

    // Its step was deleted here, and its words with it.
    fun end() {
        isOver = true
    }

    // A symbol over the keyboard makes a new line a link's, and back.
    fun turnLine() {
        when (target) {
            LineTarget.NewSubtask -> {
                target = LineTarget.NewLink
                readAddress(line.text)
            }
            LineTarget.NewLink -> target = LineTarget.NewSubtask
            is LineTarget.OfSubtask, is LineTarget.OfOwnLink -> return
        }
        typed()
    }

    // The other makes its words the note, where there is none.
    fun makeNote() {
        note.write(Typed(line.text, note.over))
        dropLine()
    }

    fun rename(subtask: Subtask) = rename(LineTarget.OfSubtask(subtask.id), subtask.label)

    fun rename(link: OwnLink) = rename(LineTarget.OfOwnLink(link.id), link.link.title)

    // Only while no other line is being written, whose words the page would have no place for.
    private fun rename(line: LineTarget, stands: String) {
        if (this.line.typed != null) return

        target = line
        this.line.write(Typed(stands, stands))
    }

    fun dropLine() {
        freeLine()
        bringBack()
        typed()
    }

    private fun freeLine() {
        target = LineTarget.NewSubtask
        line.write(Typed("", ""))
    }

    // Everything that was typed and not saved.
    fun letGo() {
        isUnsaved = false
        waiting = emptyList()
        name.letGo()
        description.letGo()
        note.letGo()
        dropLine()
        page?.let(::follow)
        keep()
    }

    fun save() {
        if (isReady) save(overWhatStands(words).copy(waiting = emptyList()), left = StepWords(waiting = waiting))
    }

    // The line alone, for the next one to begin while the rest is still written. It comes back where it could not be saved,
    // at once or after the one that is being typed by then.
    fun saveLine() {
        val written = overWhatStands(words)
        val line = written.line ?: return
        if (!isLineReady || isSaving) return

        freeLine()
        save(StepWords(line = line), left = written.copy(line = null), freed = line)
    }

    fun saveName() {
        val written = overWhatStands(words)
        if (written.name != null && name.text.isNotBlank()) save(StepWords(name = written.name), written.copy(name = null))
    }

    // `freed` is a line whose field is the next one's by now.
    private fun save(sent: StepWords, left: StepWords, freed: TypedLine? = null) {
        if (isSaving) return
        if (sent.isEmpty) {
            dropLine()
            return
        }

        resting?.cancel()
        isSaving = true
        isUnsaved = false
        scope.launch {
            val ended = store.save(roadmap, step, sent, left)
            isSaving = false
            when (ended) {
                is Ended.Made -> saved(sent, left, ended.value)
                is Ended.Refused, Ended.NotWritten -> notSaved(freed)
            }
        }
    }

    private fun saved(sent: StepWords, left: StepWords, now: StepPage?) {
        kept = left
        name.saved(sent.name)
        description.saved(sent.description)
        note.saved(sent.note)
        if (words.line == sent.line) freeLine()
        bringBack()

        now?.let(::follow)
        typed()
    }

    private fun notSaved(freed: TypedLine?) {
        waiting = waiting + listOfNotNull(freed)
        bringBack()
        typed()
        isUnsaved = true
    }

    // A line of one row has no room for two texts. So the page has shown what stands by now, and this goes in its place.
    private fun overWhatStands(words: StepWords) = words.copy(
        name = words.name?.copy(over = page?.step?.row?.title.orEmpty()),
        line = words.line?.run { copy(words = this.words.copy(over = lineStands(target) ?: this.words.over)) },
    )

    private fun lineStands(target: LineTarget): String? = when (target) {
        LineTarget.NewSubtask, LineTarget.NewLink -> null
        is LineTarget.OfSubtask -> page?.beside?.subtasks?.find { it.id == target.id }?.label
        is LineTarget.OfOwnLink -> page?.beside?.links?.find { it.id == target.id }?.link?.title
    }
}
