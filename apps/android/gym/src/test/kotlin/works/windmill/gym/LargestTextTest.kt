package works.windmill.gym

import android.accessibilityservice.AccessibilityServiceInfo
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.runAndroidComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.coach.notes.NoteEditor
import works.windmill.gym.coach.notes.NoteEditorActs
import works.windmill.gym.routines.EditorActs
import works.windmill.gym.routines.MovementDraft
import works.windmill.gym.routines.MovementForm
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutineDraft
import works.windmill.gym.routines.RoutineEditor
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.EditSets
import works.windmill.gym.workout.MovementActs
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.PlanActs
import works.windmill.gym.workout.PlanDraft
import works.windmill.gym.workout.RackRules
import works.windmill.gym.workout.Shown
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutActs
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutPage
import works.windmill.pictures.Phone
import works.windmill.pictures.assertFieldInSightOverKeyboard
import works.windmill.pictures.unwholeTexts

// The pages whose bar holds a title and an act in words, which leave each other the least room.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class LargestTextTest {
    private val program = ProgramFake(emptyList())
    private val plan = PlanLine(program.press.id, List(3) { SetTarget(10, 20.0) })
    private val draft = MovementDraft(program.press, program.press, line = 0, opened = plan)

    private fun assertWhole(
        cut: List<String>,
        lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit = {},
        page: @Composable () -> Unit,
    ) {
        val texts = unwholeTexts(lead) { WindmillTheme(Palette.Gym, content = page) }

        assertEquals(emptyList<String>(), texts.broken)
        assertEquals(cut, texts.cut)
    }

    @Test
    fun `a movement's form breaks no word`() = assertWhole(cut = listOf("bn: ব্যায়াম|এডিট…")) {
        MovementForm(draft, onChange = {}, program, onDone = {}, onClose = {})
    }

    // In German the title stands under the act.
    @Test
    fun `TalkBack reads the way out, the title and then the act`() {
        val before = "android.view.accessibility.extra.EXTRA_DATA_TEST_TRAVERSALBEFORE_VAL"
        val reader = shadowOf(RuntimeEnvironment.getApplication().getSystemService(AccessibilityManager::class.java))
        reader.setEnabledAccessibilityServiceList(listOf(AccessibilityServiceInfo()))
        reader.setEnabled(true)

        Phone(320, 640, language = "de", textScale = 2f).hold()
        runAndroidComposeUiTest<ComponentActivity> {
            setContent { WindmillTheme(Palette.Gym) { MovementForm(draft, onChange = {}, program, onDone = {}, onClose = {}) } }
            waitForIdle()

            val parts = listOf("Schließen", "Übung bearbeiten", "Speichern").map { words ->
                onNode(hasText(words) or hasContentDescription(words)).fetchSemanticsNode()
            }
            val screen = (parts.first().root as ViewRootForTest).view.accessibilityNodeProvider
            val read = parts.dropLast(1).map { part ->
                val said = screen.createAccessibilityNodeInfo(part.id)!!
                screen.addExtraDataToAccessibilityNodeInfo(part.id, said, before, null)
                said.extras.getInt(before)
            }

            assertEquals(parts.drop(1).map { it.id }, read)
        }
    }

    @Test
    fun `a routine that is made or changed breaks no word`() {
        val acts = EditorActs(onSave = {}, onClose = {}, onAdd = {}, onLine = {}, onDelete = {})
        val routine = Routine("big", "Big routine", listOf(plan))

        assertWhole(cut = emptyList(), lead = { assertFieldInSightOverKeyboard(height = 260) }) {
            RoutineEditor(RoutineDraft("big", opened = null), onChange = {}, program.program, program, isSaving = false, acts)
        }
        assertWhole(cut = listOf("bn: রুটিন|এডিট…", "fr: Modifier|la routi…")) {
            RoutineEditor(RoutineDraft("big", routine), onChange = {}, program.program, program, isSaving = false, acts)
        }
    }

    @Test
    fun `a note breaks no word, and its end is in sight while a long one is written`() {
        val acts = NoteEditorActs(onSave = {}, onDelete = {}, onClose = {})
        val write: AndroidComposeUiTest<ComponentActivity>.() -> Unit = {
            assertFieldInSightOverKeyboard(height = 260)
            onNode(hasSetTextAction()).performTextReplacement("Long note\n".repeat(20))
            waitForIdle()

            val field = onNode(hasSetTextAction()).fetchSemanticsNode()
            val paddingOfField = 16
            val endOfLastLine = field.positionInRoot.y + field.size.height - paddingOfField
            assertTrue(field.size.height > 640)
            assertTrue(endOfLastLine in 330f..380f)
        }

        assertWhole(cut = emptyList(), write) {
            var draft by remember { mutableStateOf(NoteDraft.new("note", hint = null)) }

            NoteEditor(draft, onChange = { draft = it }, NoteLength(0, 1000, fits = true), isSaving = false, acts, snackbar = {})
        }
    }

    @Test
    fun `the sets of a movement break no word`() = assertWhole(cut = listOf("bn: সেট|এডিট…", "fr: Modifier|les séri…")) {
        val acts = PlanActs(onChange = {}, onSave = {}, onSwap = {}, onRemove = {}, onClose = {})

        EditSets(PlanDraft(program.press, plan), program, isBusy = false, acts, snackbar = {})
    }

    @Test
    fun `a workout breaks no word of a routine that a person named`() {
        val store = WorkoutFake(program)
        val begun = Workout(
            "workout",
            "Ganzkörperkrafttraining am Montag",
            startedAt = store.time,
            lastSetAt = null,
            store.closesAt(store.time),
            listOf(store.walked(plan)),
            Place(program.press.id, isHidden = false),
        )
        val ofMovement = MovementActs(onEditSets = { _, _ -> }, onSwap = {}, onAdd = {}, onEdit = {})
        val acts = WorkoutActs({}, {}, {}, onCoach = {}, {}, {}, ofMovement, {}, { _, _ -> }, { _, _ -> }, { _, _ -> })

        val languages = listOf("en", "bn", "de", "es", "fr", "in", "pt-rBR", "ru")
        assertWhole(cut = languages.map { "$it: Ganzkörperkrafttrainin…" }) {
            WorkoutPage(Shown.Open(begun), program.press.id, emptyMap(), isFinishing = false, RackRules(program, store), acts, notice = null) {}
        }
    }
}
