package works.windmill.gym.coach

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.ByteArrayOutputStream
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.gym.coach.field.QuestionField

class TalkFake(
    override val title: String?,
    private val messages: List<Message>,
    override val isWhole: Boolean = true,
    private val steps: Map<String, List<ReadStep>> = emptyMap(),
) : Conversation {
    override val count = messages.size

    override fun window(first: Int, size: Int) = messages.drop(first).take(size)

    override fun place(message: String) = messages.indexOfFirst { it.id == message }.takeIf { it >= 0 }

    override suspend fun steps(answer: String) = steps[answer]

    fun with(proposal: Proposal) = TalkFake(
        title,
        messages.map { message ->
            when (message) {
                is Message.Question -> message
                is Message.Answer -> message.copy(made = message.made.map { made -> made.with(proposal) })
            }
        },
        isWhole,
        steps,
    )

    private fun Made.with(proposal: Proposal): Made =
        if (this is Made.OfProposal && this.proposal.id == proposal.id) Made.OfProposal(proposal) else this

    fun with(message: Message) = TalkFake(title, messages.filter { it.id != message.id } + message, isWhole, steps)
}

// Conversations in memory, the one last spoken in first.
class TalksFake(rows: List<ConversationRow> = emptyList(), talks: Map<String, TalkFake> = emptyMap(), isWhole: Boolean = true) : TalkStore {
    private var rows = rows
    private var kept = talks
    var isWhole = isWhole
        set(value) {
            field = value
            show()
        }

    var deletes = true

    // A deletion and a decision wait here for as long as it is held.
    val slowly = Mutex()
    var reads = true
        set(value) {
            field = value
            show()
        }

    // In their order.
    var notes = emptyList<Note>()
        private set
    var refusesNote: NoteRefusal? = null

    fun write(all: List<Note>) {
        notes = all
        show()
    }

    // The newest first, and what the next decision is answered with where it is not done.
    var proposals = emptyList<Proposal>()
        private set
    var refuses: DecisionRefusal? = null
    var writes = true
    val decisions = mutableListOf<Pair<ProposalId, Verdict>>()

    val pictures = mutableMapOf<String, ByteArray>()

    var talks by mutableStateOf<Talks>(Shown(rows, kept, isWhole))
        private set

    private fun show() {
        grown = emptyMap()
        talks = Shown(rows, kept, isWhole)
    }

    fun tell(conversation: String, message: Message) {
        val before = kept[conversation] ?: TalkFake("Big talk", emptyList())
        kept = kept + (conversation to before.with(message))
        show()
    }

    // What was read, in turn.
    val readings = mutableListOf<String>()
    private var grown = emptyMap<String, TalkFake>()

    // The words of an answer are written, which makes no newer moment.
    fun grow(conversation: String, message: Message) {
        grown = grown + (conversation to checkNotNull(grown[conversation] ?: kept[conversation]).with(message))
    }

    override suspend fun delete(conversation: String): Boolean {
        slowly.withLock {}
        if (!deletes) return false

        rows = rows.filter { it.id != conversation }
        kept = kept - conversation
        show()
        return true
    }

    override suspend fun decide(proposal: ProposalId, verdict: Verdict): Ended<DecisionRefusal> {
        slowly.withLock {}
        decisions += proposal to verdict
        refuses?.let { return Ended.Refused(it) }
        if (!writes) return Ended.NotWritten

        change(proposals.first { it.id == proposal }.copy(standing = ProposalStanding.Decided(verdict)))
        return Ended.Done
    }

    fun propose(all: List<Proposal>) {
        proposals = all
        show()
    }

    // The answer that made it shows it as it stands now.
    fun change(proposal: Proposal) {
        proposals = proposals.map { if (it.id == proposal.id) proposal else it }
        kept = kept.mapValues { (_, talk) -> talk.with(proposal) }
        show()
    }

    override suspend fun newNoteId() = "new-${notes.size}"

    override suspend fun keep(note: NoteDraft): Ended<NoteRefusal> {
        refusesNote?.let { return Ended.Refused(it) }
        if (!writes) return Ended.NotWritten

        val kept = note(note.id, note.text)
        notes = if (note.isNew) notes + kept else notes.map { if (it.id == note.id) kept else it }
        show()
        return Ended.Done
    }

    override suspend fun move(note: String, below: String?): Ended<NoteRefusal> {
        if (!writes) return Ended.NotWritten.also { show() }

        val others = notes.filter { it.id != note }
        val at = others.indexOfFirst { it.id == below } + 1
        notes = others.take(at) + notes.filter { it.id == note } + others.drop(at)
        show()
        return Ended.Done
    }

    override suspend fun deleteNote(note: String): Ended<NoteRefusal> {
        if (!writes) return Ended.NotWritten

        notes = notes.filter { it.id != note }
        show()
        return Ended.Done
    }

    override fun length(note: String) = NoteLength(note.length, most = 100, fits = note.length <= 100)

    // The fields by their conversation, and all that was kept in them, in turn.
    val typed = mutableMapOf<String?, FieldFake>()

    override suspend fun question(conversation: String?): QuestionField? = typed.getOrPut(conversation, ::FieldFake).takeIf { reads }

    override val questionBytes = 40

    var offersSetup = false

    override suspend fun offersSetup() = offersSetup

    override suspend fun keepSetupAnswered() {
        offersSetup = false
    }

    override suspend fun readAgain() {
        reads = true
    }

    private inner class Shown(
        private val rows: List<ConversationRow>,
        private val kept: Map<String, TalkFake>,
        private val isWhole: Boolean,
    ) : Talks {
        override val today: LocalDate = LocalDate.parse("2030-06-15")

        override suspend fun conversation(id: String): Conversation? {
            readings += id
            if (!reads) return null
            return grown[id] ?: kept[id] ?: TalkFake(title = null, emptyList(), isWhole)
        }

        override suspend fun conversations(): Conversations? {
            readings += "history"
            if (!reads) return null
            return RowsFake(rows, isWhole)
        }

        private val proposed = this@TalksFake.proposals

        override suspend fun proposals(): Proposals? = ProposalsFake(proposed, isWhole).takeIf { reads }

        private val written = this@TalksFake.notes

        override suspend fun notes(): Notes? = NotesFake(written, isWhole).takeIf { reads }

        override suspend fun sentPicture(id: String): SentPicture = pictures[id]?.let(SentPicture::Here) ?: SentPicture.Elsewhere
    }
}

class FieldFake(override var text: String = "", override var picture: KeptPicture? = null) : QuestionField {
    var writes = true
    val slowly = Mutex()
    val writings = mutableListOf<String>()

    override suspend fun keep(text: String, picture: AskedPicture?): Boolean {
        slowly.withLock {}
        if (!writes) return false

        this.text = text
        this.picture = when (picture) {
            null -> null
            is AskedPicture.Kept -> this.picture?.also { check(it.id == picture.id) }
            is AskedPicture.Chosen -> KeptPicture(picture.id, picture.original)
        }
        writings += listOfNotNull(text, picture?.let { "${it::class.simpleName} ${it.id}" }).joinToString(" + ")
        return true
    }
}

private class ProposalsFake(private val all: List<Proposal>, override val isWhole: Boolean) : Proposals {
    override val count = all.size

    override fun window(first: Int, size: Int) = all.drop(first).take(size)

    override fun find(proposal: ProposalId) = all.find { it.id == proposal }

    override fun waitingOn(routine: String): Proposal? = null
}

private class NotesFake(override val all: List<Note>, override val isWhole: Boolean) : Notes {
    override val most = 10
    override val hasRoom = all.size < most
}

// The first line names it, as in the app.
fun note(id: String, text: String) = Note(id, text.lineSequence().first(), text.substringAfter("\n", ""), text)

private class RowsFake(private val rows: List<ConversationRow>, override val isWhole: Boolean) : Conversations {
    override val count = rows.size
    override val hasUnsent = false

    override fun window(first: Int, size: Int) = rows.drop(first).take(size)

    override fun place(conversation: String) = rows.indexOfFirst { it.id == conversation }.takeIf { it >= 0 }
}

// By the clock on the wall, wherever this runs.
fun moment(at: String) = LocalDateTime.parse(at).atZone(ZoneId.systemDefault()).toInstant()

fun question(id: String, text: String, at: String, vararg pictures: String) =
    Message.Question(id, text, moment(at), pictures.toList())

fun answer(
    id: String,
    text: String,
    at: String,
    standing: Standing = Standing.Whole,
    read: ReadLine? = null,
    made: List<Made> = emptyList(),
    needsAccount: Boolean = false,
) = Message.Answer(id, text, moment(at), standing, read, made, needsAccount)

fun proposal(
    id: String,
    routine: String = "Legs",
    changes: List<Change> = listOf(heavier("back-squat")),
    standing: ProposalStanding = ProposalStanding.Waiting,
    author: Author = Author.Coach,
    isRemoval: Boolean = false,
    unchanged: Int = 0,
    madeAt: Instant? = null,
    lastDoneAt: Instant? = null,
    notApplied: NotApplied? = null,
) = Proposal(
    ProposalId.OfRoutine(id),
    ProposalTarget.OfRoutine(routine.lowercase(), routine, isRemoval),
    standing,
    notApplied,
    loggedSince = null,
    summary = "",
    author,
    conversation = "big",
    madeAt,
    settledAt = null,
    lastDoneAt,
    countOfChanges = if (isRemoval) null else changes.size,
    changes,
    unchanged,
)

fun heavier(movement: String) = Change(
    ChangeKind.Retargeted,
    movement,
    listOf(
        ChangedValue.CountOfSets(Sides.Changed(3, 4)),
        ChangedValue.Reps(Sides.Same(5)),
        ChangedValue.Load(Sides.Changed(100.0, 102.5)),
    ),
)

// A plain picture, wider than it is high, with a lighter lower half.
fun pictureBytes(): ByteArray {
    val picture = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888)
    for (y in 0 until 300) {
        for (x in 0 until 400) picture.setPixel(x, y, if (y < 150) Color.rgb(60, 90, 120) else Color.rgb(180, 200, 210))
    }

    return ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}
