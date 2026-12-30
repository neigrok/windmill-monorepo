package works.windmill.gym.coach.notes

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.NoteRefusal
import works.windmill.gym.coach.note

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class NotesTest {
    private val rig = CoachRig(emptyList())
    private val written = listOf("Big goal\nSmall steps", "Sore knee", "Short nights")

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h915dp-mdpi")
    }

    private fun inNotes(texts: List<String> = written, steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) {
        rig.talks.write(texts.mapIndexed { at, text -> note("n$at", text) })

        runAndroidComposeUiTest<ComponentActivity> {
            setContent { rig.Room() }
            waitForIdle()
            tap("Coach")
            onAllNodesWithContentDescription("Notes").onLast().performClick()
            waitForIdle()
            steps()
        }
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.type(words: String) {
        onNode(hasSetTextAction()).performTextReplacement(words)
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.assertShows(words: String) =
        onAllNodesWithText(words).onFirst().assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.assertGone(words: String) = onAllNodesWithText(words).assertCountEquals(0)

    private fun AndroidComposeUiTest<ComponentActivity>.act(note: String, words: String) {
        val acts = onNodeWithText(note).fetchSemanticsNode().config[SemanticsActions.CustomActions]
        assertEquals(true, runOnUiThread { acts.single { it.label == words }.action() })
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.offered(note: String): List<String> =
        onNodeWithText(note).fetchSemanticsNode().config[SemanticsActions.CustomActions].map { it.label }

    // What TalkBack says of the page, row by row.
    private fun AndroidComposeUiTest<ComponentActivity>.spoken(): List<String> =
        onAllNodes(hasScrollToIndexAction()).onLast().fetchSemanticsNode().children.mapNotNull { row ->
            val nodes = generateSequence(listOf(row)) { level -> level.flatMap { it.children }.ifEmpty { null } }.flatten()
            nodes.firstNotNullOfOrNull { node -> node.config.getOrNull(SemanticsProperties.Text)?.joinToString(" ") { it.text } }
        }

    private val texts get() = rig.talks.notes.map { it.text }

    @Test
    fun `notes are read in their order, and moved by their handle and by TalkBack`() = inNotes {
        assertEquals(
            listOf("Any agent you connect to Gym can read these too.", "Big goal Small steps", "Sore knee", "Short nights", "Add a note"),
            spoken(),
        )

        val row = onNodeWithText("Big goal")
        row.performTouchInput {
            down(Offset(right - 20f, centerY))
            repeat(20) { moveBy(Offset(0f, 9f)) }
        }
        waitForIdle()
        assertEquals(written, texts)
        row.performTouchInput { up() }
        waitForIdle()
        assertEquals(listOf("Sore knee", "Short nights", "Big goal\nSmall steps"), texts)

        assertEquals(listOf("Move up", "Move down", "Delete note"), offered("Short nights"))
        assertEquals(listOf("Move up", "Delete note"), offered("Big goal"))

        act("Short nights", "Move up")
        act("Sore knee", "Move down")
        assertEquals(listOf("Short nights", "Big goal\nSmall steps", "Sore knee"), texts)
    }

    @Test
    fun `a move that is not kept goes back, and says so`() = inNotes {
        rig.talks.writes = false
        act("Sore knee", "Move up")

        assertShows("Gym could not save this change. Try again.")
        assertEquals(listOf("Big goal Small steps", "Sore knee", "Short nights"), spoken().drop(1).dropLast(1))
    }

    @Test
    fun `a note is written over, and only one that has changed and fits is saved`() = inNotes {
        tap("Sore knee")
        onNodeWithText("Save").assertIsNotEnabled()

        type("a".repeat(80))
        assertShows("80 of 100")
        onNodeWithText("Save").assertIsEnabled()

        type("a".repeat(101))
        assertShows("This note is too long. Shorten it to save.")
        onNodeWithText("Save").assertIsNotEnabled()

        type("Good knee")
        tap("Save")
        assertEquals(listOf("Big goal\nSmall steps", "Good knee", "Short nights"), texts)
        assertShows("Good knee")
        assertShows("Notes")
    }

    @Test
    fun `what is typed is left only after a question, and stays where it cannot be kept`() = inNotes {
        tap("Sore knee")
        type("Good knee")
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
        tap("Keep editing")

        rig.talks.refusesNote = NoteRefusal.ChangedElsewhere
        tap("Save")
        assertShows("This changed elsewhere. Review the latest version.")
        assertShows("Good knee")

        onAllNodesWithContentDescription("Close").onLast().performClick()
        waitForIdle()
        tap("Discard")
        assertShows("Sore knee")
        assertEquals(written, texts)
    }

    @Test
    fun `a note is deleted after a question, from the list and from its editor`() = inNotes {
        onNodeWithText("Sore knee").performTouchInput { swipeLeft() }
        waitForIdle()
        assertShows("Delete this note?")
        tap("Cancel")
        assertEquals(written, texts)

        act("Sore knee", "Delete note")
        tap("Delete note")
        assertEquals(listOf("Big goal\nSmall steps", "Short nights"), texts)

        tap("Short nights")
        tap("Delete note")
        tap("Delete note")
        assertEquals(listOf("Big goal\nSmall steps"), texts)
        assertShows("Add a note")
    }

    @Test
    fun `one without a note is told what one may be about`() = inNotes(emptyList()) {
        tap("What I am training for")
        assertShows("What I am training for")
        type("Big goal")
        tap("Save")

        assertEquals(listOf("Big goal"), texts)
        assertGone("How I want to be talked to")

        rig.talks.isWhole = false
        rig.talks.write(emptyList())
        waitForIdle()
        assertGone("How I want to be talked to")
    }

    @Test
    fun `ten notes leave no room for another`() = inNotes(List(10) { "Note $it" }) {
        assertGone("Add a note")
        assertEquals("10 of 10 notes. Delete one to add another.", spoken().last())
    }
}
