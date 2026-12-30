package works.windmill.roadmap.kept

import kotlinx.serialization.Serializable

// A step where it stands, as the lists beside another step show it.
data class PlacedStep(val row: StepRow, val state: StepState)

// All that a step's page shows, as its roadmap stood at one moment.
data class StepPage(
    val step: PlacedStep,
    val description: String = "",
    // The links that the step itself carries, for all who see it.
    val links: List<StepLink> = emptyList(),
    val takesLinks: Boolean = true,
    // The steps it follows, those it waits for first, and the steps that follow it.
    val requires: List<PlacedStep> = emptyList(),
    val opens: List<PlacedStep> = emptyList(),
    // How many steps its Reset locks again.
    val relocks: Int = 0,
    // How many steps lock again for as long as its own Done mark is set aside by the roadmap that it opens. None where it has
    // no such mark.
    val setAside: Int? = null,
    val beside: Beside = Beside(),
    // Where everybody can open it. None while only its owner can see its roadmap.
    val link: String? = null,
    // What was typed here and not saved.
    val unsaved: StepWords = StepWords(),
) {
    // Those that hold it up, the ones that can be done now first.
    val waits get() = if (step.state == StepState.Locked) requires.filter { it.state != StepState.Done } else emptyList()

    // Whether a change has come to be, for one whose answer was lost.
    fun shows(change: StepChange): Boolean = when (change) {
        is StepChange.Rename -> step.row.title == change.title.trim()
        StepChange.DeleteNote -> beside.note.isEmpty()
        is StepChange.TickSubtask -> beside.subtasks.none { it.id == change.id && it.isDone != change.isDone }
        is StepChange.DeleteSubtask -> beside.subtasks.none { it.id == change.id }
        is StepChange.DeleteOwnLink -> beside.links.none { it.id == change.id }
        is StepChange.AddLink -> links.any { it.url == change.address }
        is StepChange.RetitleLink -> links.any { it.url == change.link.url && it.title == change.title.trim() }
        is StepChange.DeleteLink -> links.none { it.url == change.link.url && it.title == change.link.title }
        is StepChange.Require -> requires.any { it.row.id == change.step } == change.isLinked
        is StepChange.Open -> opens.any { it.row.id == change.step } == change.isLinked
        is StepChange.Recolour -> step.row.kind.hue == change.hue
        is StepChange.OpenRoadmap -> step.row.opens?.id == change.roadmap
    }
}

// An address, and the name it goes by. One that no page opens leads nowhere.
data class StepLink(val url: String, val title: String, val host: String?, val opens: String?) {
    val name get() = title.ifBlank { host ?: url }
}

// What a person keeps beside a step, for nobody else.
data class Beside(
    val note: String = "",
    // The same note as it reads, without its marks.
    val noteBlocks: List<NoteBlock> = emptyList(),
    val subtasks: List<Subtask> = emptyList(),
    val links: List<OwnLink> = emptyList(),
)

data class Subtask(val id: String, val label: String, val isDone: Boolean)

data class OwnLink(val id: String, val link: StepLink)

// Lines that stand together: a paragraph, or a list of items.
data class NoteBlock(val isList: Boolean, val lines: List<List<NoteRun>>)

data class NoteRun(val text: String, val emphasis: Emphasis? = null, val opens: String? = null)

enum class Emphasis { Bold, Italic }

// What a person typed, and what it was typed over, by which a save tells what was written elsewhere since.
@Serializable
data class Typed(val text: String, val over: String) {
    // Blanks over nothing are nothing.
    val isChange get() = text != over && (text.isNotBlank() || over.isNotBlank())
}

// The line of a step's card that is being written: something new, or one that stands and is renamed.
sealed interface LineTarget {
    data object NewSubtask : LineTarget

    data object NewLink : LineTarget

    data class OfSubtask(val id: String) : LineTarget

    data class OfOwnLink(val id: String) : LineTarget
}

data class TypedLine(val target: LineTarget, val words: Typed)

// The parts of a step's page that were typed in and not saved, each none where it was left alone.
data class StepWords(
    val name: Typed? = null,
    val description: Typed? = null,
    val note: Typed? = null,
    val line: TypedLine? = null,
    // Lines that were not saved while the next one was being typed, the first one first.
    val waiting: List<TypedLine> = emptyList(),
) {
    val isEmpty get() = this == StepWords()

    // These, and of the others whatever stands where these have nothing.
    fun with(others: StepWords) = StepWords(
        name ?: others.name,
        description ?: others.description,
        note ?: others.note,
        line ?: others.line,
        waiting.ifEmpty { others.waiting },
    )
}

// What is done to a step at once, with nothing left unsaved for it.
sealed interface StepChange {
    data class Rename(val title: String) : StepChange

    data class Recolour(val hue: Hue) : StepChange

    data object DeleteNote : StepChange

    data class TickSubtask(val id: String, val isDone: Boolean) : StepChange

    data class DeleteSubtask(val id: String) : StepChange

    data class DeleteOwnLink(val id: String) : StepChange

    data class AddLink(val address: String, val title: String) : StepChange

    data class RetitleLink(val link: StepLink, val title: String) : StepChange

    data class DeleteLink(val link: StepLink) : StepChange

    // The step follows another, or no more.
    data class Require(val step: String, val isLinked: Boolean) : StepChange

    // Another follows it, or no more.
    data class Open(val step: String, val isLinked: Boolean) : StepChange

    // It opens this roadmap from now on, or none and is ticked off by itself again.
    data class OpenRoadmap(val roadmap: String?) : StepChange
}

// A web address as it would be kept of what was typed. It `isWhole` where nothing else was, as one that was copied is.
data class TypedAddress(val address: String, val isWhole: Boolean)

enum class LinkedSide { Requires, Opens }

// The step whose two sides are chosen from: one that stands, or one that is still to be made.
sealed interface LinkedStep {
    data class Standing(val step: String) : LinkedStep

    data class New(val step: NewStep) : LinkedStep
}

// The steps that one can be linked to, as words narrow them, and those that would close a loop. They are frozen.
interface StepChoices {
    val offered: Rows<ChoiceStep>
    val looping: Rows<PlacedStep>
}

data class ChoiceStep(val step: PlacedStep, val isLinked: Boolean)
