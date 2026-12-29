package works.windmill.roadmap.steps

import kotlinx.serialization.Serializable
import works.windmill.roadmap.StepList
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
) {
    val canBeMade get() = step.title.isNotBlank()

    // A name alone is let go without a word.
    val asksBeforeClosing get() = step.description.isNotBlank()
}

// Steps that were copied somewhere, to be read back before they are added.
@Serializable
data class PastedText(val roadmap: String, val text: String, val refusal: Refusal? = null)
