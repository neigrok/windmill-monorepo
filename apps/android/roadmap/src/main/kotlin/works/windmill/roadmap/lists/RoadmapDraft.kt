package works.windmill.roadmap.lists

import kotlinx.serialization.Serializable
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.Plan

// A roadmap that is being named, with the text of a plan it begins from, where it does. The plan's own title fills an empty
// name, and goes with the plan while nobody has typed over it. `folder` is the one whose page it was begun on.
@Serializable
data class RoadmapDraft(
    val id: String,
    val folder: Folder? = null,
    val title: String = "",
    val planText: String? = null,
    val titleOfPlan: String? = null,
    val fault: FileFault? = null,
) {
    // Without a name of its own it takes that of its plan.
    fun canBeMade(plan: Plan?) = if (planText == null) title.isNotBlank() else plan != null && (title.isNotBlank() || plan.title != null)

    // Whether closing it would lose what a person typed or chose.
    val holdsWords get() = title.isNotBlank() || planText != null

    fun with(text: String, plan: Plan): RoadmapDraft {
        val named = if (title.isBlank()) plan.title else null
        return copy(title = named ?: title, planText = text, titleOfPlan = named, fault = null)
    }

    fun withoutPlan() = copy(title = if (title == titleOfPlan) "" else title, planText = null, titleOfPlan = null)

    fun made(plan: Plan?) = NewRoadmap(id, title.trim(), plan, folder?.id)
}

// Why a file is no plan. The system may not even say which one it was.
@Serializable
data class FileFault(val kind: Kind, val name: String? = null) {
    enum class Kind { NotOpened, NotRead, TooLarge }
}
