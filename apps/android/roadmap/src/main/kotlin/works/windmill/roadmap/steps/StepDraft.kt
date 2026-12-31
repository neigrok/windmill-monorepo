package works.windmill.roadmap.steps

import kotlinx.serialization.Serializable
import works.windmill.roadmap.StepList
import works.windmill.roadmap.kept.HalfMadeStep
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.Refusal

// A step that is being typed. Its places are folded under the line that says where it will stand, and one of their lists may
// be open over the form.
@Serializable
data class StepDraft(
    val step: NewStep,
    val refusal: Refusal? = null,
    val isUnfolded: Boolean = false,
    val list: StepList? = null,
    // What is written in its list of links and not added yet.
    val line: String = "",
) {
    // As it was left: what was written among its links is seen in their list alone.
    constructor(left: HalfMadeStep) : this(
        left.step,
        isUnfolded = left.line.isNotEmpty(),
        list = StepList.Links.takeIf { left.line.isNotEmpty() },
        line = left.line,
    )

    val canBeMade get() = step.title.isNotBlank()

    val halfMade get() = HalfMadeStep(step, line)

    // What took more than a name and a few taps to give.
    val asksBeforeClosing get() = step.description.isNotBlank() || step.links.isNotEmpty()
}

// Steps that were copied somewhere, to be read back before they are added.
@Serializable
data class PastedText(val roadmap: String, val text: String, val refusal: Refusal? = null)
