package works.windmill.roadmap.kept

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import works.windmill.coach.AskedActs
import works.windmill.design.over.ReportTrouble

// How long a step that has been ticked off stands where it stood.
val STANDS = 2.seconds

// A second tap within this is the first one's, and takes nothing back.
private val DOUBLE_TAP = 500.milliseconds

// How long a row stays lit before the light fades: one that was unlocked, and one that was made.
private val UNLOCKED_LIGHT = 600.milliseconds
private val MADE_LIGHT = 2.seconds

// Stands for the text of a plan that was too long to be kept with the pages.
const val HELD_BY_WORK = ""

// What a person asks of the store, from the tap to its answer. It outlives the screen, and lives on the main thread.
class RoadmapWork(val store: RoadmapStore, private val scope: CoroutineScope) {
    // Something is being made, changed or deleted, and a second tap would do it twice.
    var isBusy by mutableStateOf(false)
        private set

    // What the person is asked about.
    var asked by mutableStateOf<Deletion?>(null)
        private set

    // The roadmap that the person is sharing. A sign-in that this leads to lies over it, and it goes on afterwards.
    var sharing by mutableStateOf<String?>(null)
        private set

    // The last answer, until a screen has taken it.
    var answer by mutableStateOf<Answer?>(null)
        private set

    // The plan that was read last.
    private var reading: ReadPlan? = null

    // The copy that was asked for last.
    var fork by mutableStateOf<Fork?>(null)
        private set

    // Rows that are lit, since they have just been unlocked or made.
    var lit by mutableStateOf<Set<String>>(emptySet())
        private set

    // Steps that have been made and not been shown yet, the first one first.
    var made by mutableStateOf<List<String>>(emptyList())
        private set

    // Steps that were ticked off a moment ago, by whether they still are: a second tap takes the tick back. The Board stands
    // still until all of them have settled.
    private val settling = mutableStateMapOf<String, Boolean>()

    val isSettling get() = settling.isNotEmpty()

    private val marks = mutableMapOf<String, Job>()
    private val unlocked = mutableMapOf<String, Set<String>>()
    private val takenBackAtOnce = mutableSetOf<String>()
    private var standing: Job? = null
    private var light: Job? = null

    // What is being written on the pages of steps, by its roadmap and its step.
    private val edits = mutableMapOf<Pair<String, String>, StepEdit>()

    fun edit(roadmap: String, step: String): StepEdit =
        edits.getOrPut(roadmap to step) { StepEdit(roadmap, step, store, scope) }

    // Where its roadmap has gone elsewhere meanwhile, it is among what was set aside.
    fun keep(step: HalfMadeStep, roadmap: OpenRoadmap) {
        scope.launch { store.keep(roadmap, step) }
    }

    // The person closed its form.
    fun letGo(step: NewStep, roadmap: OpenRoadmap) {
        scope.launch { store.keep(roadmap, step.id, StepWords()) }
    }

    // One change to a step after another, however fast they come. The page shows what it comes to.
    fun change(roadmap: String, step: String, change: StepChange) {
        scope.launch { changed(roadmap, step, change)?.let(::refuse) }
    }

    // The same for a form that stays open until it knows. None where the change is made.
    suspend fun changed(roadmap: String, step: String, change: StepChange): Refusal? =
        when (val ended = store.change(roadmap, step, change)) {
            is Ended.Made -> null
            is Ended.Refused -> ended.why
            Ended.NotWritten -> Refusal.Other
        }

    // The same for what a roadmap says of itself.
    fun change(roadmap: String, change: RoadmapChange, onEnd: (isMade: Boolean) -> Unit = {}) =
        write(onEnd) { store.change(roadmap, change) }

    // Where this is not written, the person is told once more another time.
    fun clearLanded(roadmap: String, landed: LandedStep) {
        scope.launch { store.clearLanded(roadmap, landed) }
    }

    // Two that are moved one after the other are both moved, however fast that comes.
    fun file(roadmap: String, folder: String?) = write { store.file(roadmap, folder) }

    fun writeGuide(folder: Folder, words: Typed, onEnd: (isMade: Boolean) -> Unit) = write(onEnd) { store.writeGuide(folder.id, words) }

    // Beside whatever else is being done. A refusal is told, wherever the person has gone since.
    private fun write(onEnd: (isMade: Boolean) -> Unit = {}, perform: suspend () -> Ended<Unit>) {
        scope.launch {
            val ended = perform()
            when (ended) {
                is Ended.Made -> Unit
                is Ended.Refused -> refuse(ended.why)
                Ended.NotWritten -> refuse(Refusal.Other)
            }
            onEnd(ended is Ended.Made)
        }
    }

    fun beginSharing(roadmap: String) {
        sharing = roadmap
    }

    fun endSharing() {
        sharing = null
    }

    // The roadmap as it stands once the person has said where its file goes.
    fun export(roadmap: OpenRoadmap, shownName: String, write: suspend (String) -> Boolean) {
        scope.launch {
            val file = roadmap.exported(shownName)
            if (file == null || !write(file.text)) refuse(Refusal.NotExported)
        }
    }

    // Of somebody else's roadmap, under the name that the copy is to have.
    fun fork(roadmap: String, copyId: String) {
        val last = fork
        if (last?.copyId == copyId && last.end == null) return

        val asked = Fork(copyId)
        fork = asked
        scope.launch {
            val end = store.shared.fork(roadmap, copyId)
            if (fork == asked) fork = Fork(copyId, end)
        }
    }

    // Nobody waits for what came of it any more.
    fun leaveFork() {
        fork = null
    }

    // Each waits for the network, and nothing else waits for it.
    val blocks = AskedActs<Block, Outcome.Blocked>(scope)
    val reports = AskedActs<RoadmapReport, Outcome.Reported>(scope)

    fun block(block: Block) = blocks.ask(block) { Outcome.Blocked(it, store.shared.put(it)) }

    fun report(report: RoadmapReport) = reports.ask(report) { Outcome.Reported(it, store.shared.report(it)) }

    // None for a step that has not been touched.
    fun mark(step: String): Boolean? = settling[step]

    // The row fills at the tap, and every other one that is settling stands as long as it does. False for a second tap, which
    // does nothing.
    fun complete(roadmap: String, step: String, stands: Duration = STANDS): Boolean {
        if (step in settling) return false

        settling[step] = true
        takenBackAtOnce += step
        scope.launch {
            delay(DOUBLE_TAP)
            takenBackAtOnce -= step
        }

        marks[step] = scope.launch {
            when (val ended = store.mark(roadmap, step, isDone = true)) {
                is Ended.Made -> if (step in settling) unlocked[step] = ended.value
                is Ended.Refused -> undoTick(step, ended.why)
                Ended.NotWritten -> undoTick(step, Refusal.Other)
            }
        }

        standing?.cancel()
        standing = scope.launch {
            delay(stands)
            marks.values.toList().joinAll()
            settle()
        }
        return true
    }

    private fun undoTick(step: String, why: Refusal) {
        settling -= step
        answer = Answer.Refused(why)
    }

    // The same for the tap that takes the tick back.
    fun takeBack(roadmap: String, step: String): Boolean {
        if (settling[step] != true || step in takenBackAtOnce) return false

        settling[step] = false
        val ticked = marks[step]
        marks[step] = scope.launch {
            ticked?.join()
            when (val ended = store.mark(roadmap, step, isDone = false)) {
                is Ended.Made -> {
                    settling -= step
                    unlocked -= step
                }
                is Ended.Refused -> keepTick(step, ended.why)
                Ended.NotWritten -> keepTick(step, Refusal.Other)
            }
        }
        return true
    }

    private fun keepTick(step: String, why: Refusal) {
        settling[step] = true
        answer = Answer.Refused(why)
    }

    // The ticked rows go to Done, and what they have unlocked is lit.
    fun settle() {
        standing?.cancel()
        standing = null
        if (settling.isEmpty()) return

        val opened = unlocked.values.flatten().toSet()
        settling.clear()
        unlocked.clear()
        marks.clear()
        if (opened.isNotEmpty()) light(opened, UNLOCKED_LIGHT)
    }

    // They are in sight now.
    fun lightMade() {
        light(made.toSet(), MADE_LIGHT)
        made = emptyList()
    }

    private fun light(steps: Set<String>, lasts: Duration) {
        light?.cancel()
        lit = steps
        light = scope.launch {
            delay(lasts)
            lit = emptySet()
        }
    }

    fun reset(roadmap: String, step: String) = act({ store.mark(roadmap, step, isDone = false) }) { Answer.Reset }

    fun recolour(roadmap: String, chosen: Chosen, hue: Hue) = act({ store.recolour(roadmap, chosen, hue) }) { Answer.Recoloured }

    fun create(draft: NewStep) = act({ store.create(draft) }) {
        made = listOf(draft.id)
        Answer.StepsMade(made)
    }

    fun create(draft: NewRoadmap) = act({ store.create(draft) }) { Answer.RoadmapMade(draft.id) }

    fun createFolder(name: String, roadmap: String?) = nameFolder { store.createFolder(name, roadmap) }

    fun renameFolder(folder: Folder, name: String) = nameFolder { store.renameFolder(folder.id, name) }

    private fun nameFolder(name: suspend () -> Ended<Unit>) = act(name, refused = Answer::NameRefused) { Answer.FolderNamed }

    fun discard(from: Roadmaps, changes: Set<String>) = act({ store.discard(from, changes) }) { null }

    fun add(plan: Plan, roadmap: String) = act({ store.add(plan, roadmap) }) { steps ->
        made = steps
        Answer.StepsMade(steps)
    }

    fun askAboutStep(roadmap: String, step: String) = ask { store.deletionOfStep(roadmap, step) }

    fun askAboutSteps(roadmap: String, chosen: Chosen) = ask { store.deletionOfSteps(roadmap, chosen) }

    fun askAboutRoadmap(roadmap: String) = ask { store.deletionOfRoadmap(roadmap) }

    // One that holds nothing goes at once.
    fun askAboutFolder(folder: Folder) = act({ store.deletionOfFolder(folder.id) }) { deletion ->
        if (deletion.holdsNothing) delete(deletion) else asked = deletion
        null
    }

    private fun ask(read: suspend () -> Ended<Deletion>) = act(read) { deletion ->
        asked = deletion
        null
    }

    // The folder that is asked about goes on as it stands now. One that was deleted elsewhere is not asked about any more.
    fun follow(roadmaps: Roadmaps) {
        val deletion = asked as? Deletion.OfFolder ?: return
        asked = roadmaps.standing(deletion.folder)?.let { deletion.copy(folder = it) }
    }

    fun cancel() {
        asked = null
    }

    // What a person was asked about, or the part of it that they have chosen.
    fun confirm(deletion: Deletion) {
        if (asked == null) return

        asked = null
        delete(deletion)
    }

    private fun delete(deletion: Deletion) {
        act({ store.delete(deletion) }) {
            // The store has let go of the words of what is gone, and holds those of the others.
            val gone = edits.filterKeys { (roadmap, _) -> deletion.touches(roadmap) }
            gone.values.forEach(StepEdit::end)
            edits -= gone.keys
            Answer.Deleted(deletion)
        }
    }

    // One thing at a time. What it comes to is an answer, or nothing where the lists show it.
    private fun <T> act(perform: suspend () -> Ended<T>, refused: (Refusal) -> Answer = Answer::Refused, answered: (T) -> Answer?) {
        if (isBusy) return

        answer = null
        isBusy = true
        scope.launch {
            val ended = perform()
            isBusy = false
            when (ended) {
                is Ended.Made -> answered(ended.value)?.let { answer = it }
                is Ended.Refused -> answer = refused(ended.why)
                Ended.NotWritten -> answer = refused(Refusal.Other)
            }
        }
    }

    // What is known to be refused before the store is asked.
    fun refuse(why: Refusal) {
        answer = Answer.Refused(why)
    }

    fun remember(roadmap: String) {
        scope.launch { store.remember(roadmap) }
    }

    // An id for something new. Without one nothing new can begin, and the answer says so.
    suspend fun <T : Any> begun(begin: suspend RoadmapStore.() -> T?): T? {
        val begun = store.begin()
        if (begun == null) answer = Answer.Refused(Refusal.Other)
        return begun
    }

    // What a text holds, read once. None where it is no plan, or where its text went with an app that was ended.
    suspend fun read(text: String, into: String?): Plan? {
        val last = reading?.takeIf { it.into == into && (text == it.text || text == HELD_BY_WORK) }
        if (last != null) return last.plan
        if (text == HELD_BY_WORK) return null

        val plan = store.readPlan(text, into) ?: return null
        reading = ReadPlan(text, into, plan)
        return plan
    }

    private class ReadPlan(val text: String, val into: String?, val plan: Plan)

    fun take(taken: Answer) {
        if (answer == taken) answer = null
    }

    sealed interface Answer {
        data class StepsMade(val steps: List<String>) : Answer

        data class RoadmapMade(val roadmap: String) : Answer

        data object FolderNamed : Answer

        data class NameRefused(val why: Refusal) : Answer

        data class Deleted(val deletion: Deletion) : Answer

        data object Reset : Answer

        data object Recoloured : Answer

        data class Refused(val why: Refusal) : Answer
    }

    // What came of something that a service was asked for.
    sealed interface Outcome {
        data class Blocked(val block: Block, val end: BlockEnd) : Outcome

        data class Reported(val report: RoadmapReport, val trouble: ReportTrouble?) : Outcome
    }
}
