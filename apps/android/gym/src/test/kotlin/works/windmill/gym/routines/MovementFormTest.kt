package works.windmill.gym.routines

import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.brokenWords

@RunWith(RobolectricTestRunner::class)
class MovementFormTest {
    @Test
    fun `no name of what is set breaks at the largest text on a narrow phone, in any language`() {
        val program = ProgramFake(emptyList())
        val plan = PlanLine(program.press.id, List(3) { SetTarget(10, 20.0) })
        val draft = MovementDraft(program.press, program.press, line = 0, opened = plan)

        val broken = brokenWords {
            WindmillTheme(Palette.Gym) { MovementForm(draft, onChange = {}, program, onDone = {}, onClose = {}) }
        }

        val titlesBesideTwoActs = listOf("de: Übun|g bearbeiten", "fr: Modi|fier l’exercice", "ru: Изм|енить упражнение")
        val headBesideTwoSymbols = "ru: Оборудовани|е"
        val unitOfLoad = "in: kg |masing-masin|g"
        assertEquals((titlesBesideTwoActs + headBesideTwoSymbols + unitOfLoad).sorted(), broken.sorted())
    }
}
