package works.windmill.roadmap.steps

import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.StepChange

class ListedStepTest {
    @Test
    fun `of two quick taps on a step still to be made the second goes on from the first`() {
        val pages = RoadmapPages()
        val draft = StepDraft(NewStep(id = "new", roadmap = "big", title = "New task"))
        pages.startStep(draft)

        val shown = DraftedStep(draft.step, pages)
        shown.change(StepChange.Require("one", isLinked = true))
        shown.change(StepChange.Open("two", isLinked = true))

        val typed = draft.step.copy(requires = listOf("one"), opens = listOf("two"))
        assertEquals(StepDraft(typed), pages.open.step)
    }
}
