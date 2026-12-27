package works.windmill.roadmap.steps

import kotlinx.serialization.Serializable
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.Refusal

// A step that is being typed, after the step it was begun from, where it was.
@Serializable
data class StepDraft(
    val id: String,
    val roadmap: String,
    val after: String? = null,
    val title: String = "",
    val description: String = "",
    val refusal: Refusal? = null,
) {
    val canBeMade get() = title.isNotBlank()

    // A name alone is let go without a word.
    val asksBeforeClosing get() = description.isNotBlank()

    val made get() = NewStep(id, roadmap, title.trim(), description.trim(), after)
}

// Steps that were copied somewhere, to be read back before they are added.
@Serializable
data class PastedText(val roadmap: String, val text: String, val refusal: Refusal? = null)
