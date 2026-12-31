package works.windmill.roadmap.kept

import kotlinx.serialization.Serializable

// A step that is still to be made, with what was chosen of its places. Without a hue it takes the one new steps begin with.
@Serializable
data class NewStep(
    val id: String,
    val roadmap: String,
    val title: String = "",
    val description: String = "",
    val hue: Hue? = null,
    val requires: List<String> = emptyList(),
    val opens: List<String> = emptyList(),
    // The roadmap that it opens.
    val opened: String? = null,
    val links: List<NewLink> = emptyList(),
) {
    // What its page depends on, which no letter of its texts changes.
    val places get() = copy(title = "", description = "")

    val trimmed get() = copy(title = title.trim(), description = description.trim())

    // Nothing is kept beside a step before it is made.
    fun with(change: StepChange): NewStep = when (change) {
        is StepChange.Rename -> copy(title = change.title)
        is StepChange.Recolour -> copy(hue = change.hue)
        is StepChange.Require -> copy(requires = requires.linked(change.step, change.isLinked))
        is StepChange.Open -> copy(opens = opens.linked(change.step, change.isLinked))
        is StepChange.OpenRoadmap -> copy(opened = change.roadmap)
        is StepChange.AddLink -> copy(links = links + NewLink(change.address, change.title.trim()))
        is StepChange.RetitleLink -> {
            val old = NewLink(change.link.url, change.link.title)
            copy(links = links.map { if (it == old) it.copy(title = change.title.trim()) else it })
        }
        is StepChange.DeleteLink -> copy(links = links - NewLink(change.link.url, change.link.title))
        StepChange.DeleteNote, is StepChange.TickSubtask, is StepChange.DeleteSubtask, is StepChange.DeleteOwnLink -> this
    }

    private fun List<String>.linked(step: String, isLinked: Boolean) = if (isLinked) this - step + step else this - step
}

@Serializable
data class NewLink(val url: String, val title: String)

// A step as its form was left, with what is written in its list of links and not added yet.
data class HalfMadeStep(val step: NewStep, val line: String = "")
