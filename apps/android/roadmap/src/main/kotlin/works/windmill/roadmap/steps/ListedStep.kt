package works.windmill.roadmap.steps

import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.LinkedStep
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepPage

// The step whose places a list shows and changes.
interface ListedStep {
    val linked: LinkedStep

    // What is written in its list of links and not added yet. Only a step that is still to be made has a place for it.
    val line: String

    // None where it is not there any more.
    suspend fun page(roadmap: OpenRoadmap): StepPage?

    // None where the change is made.
    suspend fun changed(change: StepChange): Refusal?

    // The same for a row that waits for no answer.
    fun change(change: StepChange)

    fun write(line: String)
}

// One that stands is changed at once.
data class StandingStep(val step: String, val roadmap: String, private val work: RoadmapWork) : ListedStep {
    override val linked get() = LinkedStep.Standing(step)
    override val line get() = ""

    override suspend fun page(roadmap: OpenRoadmap) = roadmap.page(step)

    override suspend fun changed(change: StepChange) = work.changed(roadmap, step, change)

    override fun change(change: StepChange) = work.change(roadmap, step, change)

    override fun write(line: String) = Unit
}

// One that is still to be made waits for Create with all that is chosen.
data class DraftedStep(val step: NewStep, private val pages: RoadmapPages) : ListedStep {
    override val line get() = pages.open.step?.line.orEmpty()
    override val linked get() = LinkedStep.New(step.places)

    override suspend fun page(roadmap: OpenRoadmap) = roadmap.page(step.places)

    override suspend fun changed(change: StepChange): Refusal? {
        change(change)
        return null
    }

    // Of two quick taps the second one goes on from the first.
    override fun change(change: StepChange) {
        val now = pages.open.step ?: return
        pages.change(now.copy(step = now.step.with(change), refusal = null))
    }

    override fun write(line: String) {
        pages.open.step?.let { pages.change(it.copy(line = line)) }
    }
}
