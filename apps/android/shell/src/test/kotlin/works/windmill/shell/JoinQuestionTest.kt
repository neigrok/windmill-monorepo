package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.runComposeUiTest
import androidx.compose.ui.test.swipeUp
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.core.CountedWork
import works.windmill.core.LaneName
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class JoinQuestionTest {
    private fun work(lane: LaneName, vararg records: Pair<String, Int>, drafts: Int = 0) =
        CountedWork(lane, records.associate { (type, count) -> type to count.toULong() }, drafts.toULong())

    // What is said, without the buttons.
    private fun ComposeUiTest.said(): List<String> {
        val isWords = SemanticsMatcher("words") { it.config.getOrNull(SemanticsActions.OnClick) == null && SemanticsProperties.Text in it.config }

        return onAllNodes(isWords).fetchSemanticsNodes().flatMap { it.config[SemanticsProperties.Text] }.map { it.text }
    }

    private fun asked(asked: List<CountedWork>, joining: List<CountedWork> = emptyList(), uses: ComposeUiTest.(answers: List<String>) -> Unit) =
        runComposeUiTest {
            val answers = mutableListOf<String>()
            var isDiscarding by mutableStateOf(false)
            setContent {
                WindmillTheme(Palette.Shell) {
                    JoinQuestion(
                        asked,
                        joining,
                        isDiscarding,
                        onAdd = { answers += "add" },
                        onDiscarding = { isDiscarding = it },
                        onDiscard = { answers += "discard" },
                        onCancel = { answers += "cancel" },
                    )
                }
            }
            uses(answers)
        }

    @Test
    fun `one thing is asked about as one, and is discarded only when that is said twice`() =
        asked(listOf(work(LaneName.JOURNAL, "journalState" to 1, "page" to 1))) { answers ->
            val question = "This phone has 1 journal page from before you signed in. Your account already has journal pages. " +
                "Add it, or discard it from this phone."
            assertEquals(listOf("Add to your account?", question), said())

            onNodeWithText("Discard").performClick()
            waitForIdle()
            assertEquals(listOf("Discard 1 journal page?", "It is deleted from this phone. You can’t undo this."), said())
            assertEquals(emptyList<String>(), answers)

            onNodeWithText("Cancel").performClick()
            waitForIdle()
            assertEquals(listOf("Add to your account?", question), said())

            onNodeWithText("Discard").performClick()
            waitForIdle()
            onNodeWithText("Discard").performClick()
            assertEquals(listOf("discard"), answers)
        }

    @Test
    fun `every room's work is named in one order, and what joins either way beside it`() {
        val gym = work(LaneName.GYM, "set" to 9, "routine" to 1, "session" to 2, drafts = 1)
        val roadmap = work(LaneName.ROADMAP, "tree" to 1, "node" to 5)
        val journal = work(LaneName.JOURNAL, "journalState" to 1, "page" to 3)

        asked(listOf(roadmap, gym), joining = listOf(journal)) {
            val things = "2 workouts, 1 routine, 1 unsaved change and 1 roadmap"
            val joins = "Either way, 3 journal pages will join your account."
            val question = "This phone has $things from before you signed in. Your account already has training and roadmaps. " +
                "Add them, or discard them from this phone.\n\n$joins"
            assertEquals(listOf("Add to your account?", question), said())

            onNodeWithText("Discard").performClick()
            waitForIdle()
            assertEquals(listOf("Discard all of it?", "$things are deleted from this phone. You can’t undo this.\n\n$joins"), said())
        }
    }

    @Test
    fun `records that have no name of their own are counted as changes, and what the journal notes for itself is none`() =
        asked(listOf(work(LaneName.GYM, "prefs" to 1, "exerciseName" to 1), work(LaneName.JOURNAL, "journalState" to 1, drafts = 2))) {
            val question = "This phone has 2 changes and 2 unsaved changes from before you signed in. " +
                "Your account already has training and journal pages. Add them, or discard them from this phone."
            assertEquals(listOf("Add to your account?", question), said())
        }

    @Test
    fun `in German and in text of twice the size a finger reaches the end of the question, where what joins either way stands`() {
        RuntimeEnvironment.setQualifiers("de-w360dp-h724dp-mdpi")
        RuntimeEnvironment.setFontScale(2f)
        val gym = work(LaneName.GYM, "session" to 2, "routine" to 1)
        val journal = work(LaneName.JOURNAL, "page" to 3)

        asked(listOf(gym), joining = listOf(journal)) {
            val question = onNodeWithText("So oder so", substring = true)
            fun isWhole(): Boolean {
                val node = question.fetchSemanticsNode()
                return node.positionInRoot.y + node.size.height <= node.boundsInRoot.bottom
            }
            assertEquals(false, isWhole())

            onNode(hasScrollAction()).performTouchInput { repeat(5) { swipeUp() } }
            waitForIdle()
            assertEquals(true, isWhole())
        }
    }
}
