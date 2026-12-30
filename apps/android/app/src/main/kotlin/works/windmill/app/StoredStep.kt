package works.windmill.app

import java.time.Instant
import works.windmill.core.BoardStep
import works.windmill.core.DraftLine
import works.windmill.core.Emphasis as StoredEmphasis
import works.windmill.core.HeldChoices
import works.windmill.core.HeldOpenable
import works.windmill.core.LeadsBack as StoredLeadsBack
import works.windmill.core.LineTarget as StoredTarget
import works.windmill.core.NoteBlock as StoredBlock
import works.windmill.core.NoteRun as StoredRun
import works.windmill.core.StepLink as StoredLink
import works.windmill.core.StepPage as StoredPage
import works.windmill.core.StepPageDraft
import works.windmill.core.TypedWords
import works.windmill.journal.wellFormed
import works.windmill.roadmap.kept.Beside
import works.windmill.roadmap.kept.ChoiceStep
import works.windmill.roadmap.kept.Emphasis
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.LeadsBack
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.NoteBlock
import works.windmill.roadmap.kept.NoteRun
import works.windmill.roadmap.kept.Openable
import works.windmill.roadmap.kept.OpenableRow
import works.windmill.roadmap.kept.OwnLink
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.Rows
import works.windmill.roadmap.kept.StepChoices
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Subtask
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedLine

// One step's page between the library and the room.
internal fun shownPage(held: StoredPage, kinds: Map<Hue, Kind>) = StepPage(
    step = placed(held.step, kinds),
    description = held.description,
    addedAt = held.createdAt?.let { Instant.ofEpochMilli(it.toLong()) },
    links = held.links.map(::shownLink),
    takesLinks = held.takesLinks,
    requires = held.requires.map { placed(it, kinds) },
    opens = held.opens.map { placed(it, kinds) },
    relocks = held.relocks.toInt(),
    setAside = held.setAside?.toInt(),
    beside = Beside(
        note = held.note,
        noteBlocks = held.noteBlocks.map(::shownBlock),
        subtasks = held.subtasks.map { Subtask(it.id, it.label, it.isDone) },
        links = held.ownLinks.map { OwnLink(it.id, shownLink(it.link)) },
    ),
    unsaved = shownWords(held.draft),
)

// The steps that one can be linked to stay in the library, and a window of them is read from memory.
internal class StoredChoices(private val held: HeldChoices, private val kinds: Map<Hue, Kind>) : StepChoices {
    private val shape = held.shape()

    override val offered = object : Rows<ChoiceStep> {
        override val count = shape.count.toInt()

        override fun window(first: Int, size: Int) =
            held.window(first.toUInt(), size.toUInt()).map { ChoiceStep(placed(it.step, kinds), it.isLinked) }
    }

    override val looping = object : Rows<PlacedStep> {
        override val count = shape.looping.toInt()

        override fun window(first: Int, size: Int) =
            held.looping(first.toUInt(), size.toUInt()).map { placed(it, kinds) }
    }
}

// A person's roadmaps, of which one step may open one.
internal class StoredOpenable(private val held: HeldOpenable, private val lane: PhoneDevice.Lane) : Openable {
    override suspend fun rows(words: String, unfolded: Set<String>) = lane.ask {
        held.rows(wellFormed(words), unfolded.toList()).map { row ->
            val counts = row.counts?.let(::shownCounts)
            OpenableRow(
                row.id,
                row.title?.ifBlank { null },
                counts,
                row.depth.toInt(),
                row.holdsOthers,
                row.leadsBack?.let(::shownLeadsBack),
                row.isOnItsWay,
            )
        }
    }

    override suspend fun above(roadmap: String) = lane.ask { held.above(roadmap) }
}

private fun shownLeadsBack(held: StoredLeadsBack): LeadsBack = when (held) {
    StoredLeadsBack.THIS -> LeadsBack.This
    StoredLeadsBack.HOLDS -> LeadsBack.Holds
    StoredLeadsBack.OPENS -> LeadsBack.Opens
}

private fun placed(held: BoardStep, kinds: Map<Hue, Kind>) = PlacedStep(shownRow(held, kinds), shownState(held.column))

internal fun shownLink(held: StoredLink) = StepLink(held.url, held.title, held.host, held.opens)

private fun shownBlock(held: StoredBlock) = NoteBlock(held.isList, held.lines.map { it.map(::shownRun) })

private fun shownRun(held: StoredRun): NoteRun {
    val emphasis = when (held.emphasis) {
        StoredEmphasis.BOLD -> Emphasis.Bold
        StoredEmphasis.ITALIC -> Emphasis.Italic
        null -> null
    }

    return NoteRun(held.text, emphasis, held.opens)
}

private fun shownWords(held: StepPageDraft) = StepWords(
    held.name?.let(::shownTyped),
    held.description?.let(::shownTyped),
    held.note?.let(::shownTyped),
    held.line?.let(::shownLine),
    held.waiting.map(::shownLine),
)

private fun shownLine(held: DraftLine) = TypedLine(shownTarget(held.target), shownTyped(held.words))

private fun shownTyped(held: TypedWords) = Typed(held.text, held.over)

internal fun storedWords(words: StepWords) = StepPageDraft(
    words.name?.let(::storedTyped),
    words.description?.let(::storedTyped),
    words.note?.let(::storedTyped),
    words.line?.let(::storedLine),
    words.waiting.map(::storedLine),
)

private fun storedLine(line: TypedLine) = DraftLine(storedTarget(line.target), storedTyped(line.words))

internal fun storedTyped(typed: Typed) = TypedWords(wellFormed(typed.text), wellFormed(typed.over))

private fun shownTarget(held: StoredTarget): LineTarget = when (held) {
    StoredTarget.NewSubtask -> LineTarget.NewSubtask
    StoredTarget.NewLink -> LineTarget.NewLink
    is StoredTarget.Subtask -> LineTarget.OfSubtask(held.id)
    is StoredTarget.OwnLink -> LineTarget.OfOwnLink(held.id)
}

private fun storedTarget(target: LineTarget): StoredTarget = when (target) {
    LineTarget.NewSubtask -> StoredTarget.NewSubtask
    LineTarget.NewLink -> StoredTarget.NewLink
    is LineTarget.OfSubtask -> StoredTarget.Subtask(target.id)
    is LineTarget.OfOwnLink -> StoredTarget.OwnLink(target.id)
}
