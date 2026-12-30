package works.windmill.roadmap.steps

import kotlinx.serialization.Serializable
import works.windmill.roadmap.StepList
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange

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
    val canBeMade get() = step.title.isNotBlank()

    // The step with that line among its links, for its words to be kept.
    val withLine get() = if (line.isBlank()) step else step.with(StepChange.AddLink(line, title = ""))

    // What took more than a name and a few taps to give.
    val asksBeforeClosing get() = step.description.isNotBlank() || step.links.isNotEmpty()
}

// Steps that were copied somewhere, to be read back before they are added.
@Serializable
data class PastedText(val roadmap: String, val text: String, val refusal: Refusal? = null)
