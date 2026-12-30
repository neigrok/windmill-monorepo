package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.runComposeUiTest
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class DeleteAccountPageTest {
    @Test
    fun `nothing is deleted before the phone has counted what goes and its person has typed the address`() = runComposeUiTest {
        var goes by mutableStateOf<GoesToo?>(null)
        var isUnderWay by mutableStateOf(false)
        val done = mutableListOf<String>()
        val acts = DeletionActs({ done += "types" }, { done += "deletes" }, { done += "tries again" }, { done += "updates" }, { done += "signs in" })
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", goes, isUnderWay, refusal = null, { it == "john@example.com" }, acts, { done += "goes back" })
            }
        }
        // The bar names the page by the same words.
        fun deletes() = onNode(hasText("Delete account") and hasClickAction())

        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        deletes().assertIsNotEnabled()
        goes = GoesToo(unsent = 2, hasSetAside = true)
        waitForIdle()
        onNodeWithText("2 changes on this phone haven’t been confirmed by your account. They are deleted too.").assertIsDisplayed()
        onNodeWithText("This phone also keeps a damaged file", substring = true).assertExists()
        deletes().assertIsEnabled()

        onNode(hasSetTextAction()).performTextReplacement("jane@example.com")
        deletes().assertIsNotEnabled()
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        deletes().performClick()
        isUnderWay = true
        waitForIdle()
        onNodeWithText("Deleting…").assertIsNotEnabled()
        onNodeWithContentDescription("Back").performClick()
        assertEquals(listOf("types", "types", "types", "deletes"), done)
    }

    @Test
    fun `whatever stands in the way has one way on`() = runComposeUiTest {
        var refusal by mutableStateOf(DeletionRefusal.NoAnswer)
        val done = mutableListOf<String>()
        val acts = DeletionActs({ done += "types" }, { done += "deletes" }, { done += "tries again" }, { done += "updates" }, { done += "signs in" })
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", goes = null, isUnderWay = false, refusal, { it.isNotEmpty() }, acts, onBack = {})
            }
        }
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")

        val ways = DeletionRefusal.entries.map { why ->
            refusal = why
            waitForIdle()
            val button = when (why) {
                DeletionRefusal.NewerAppAlone -> "Get the update"
                DeletionRefusal.SignedOut, DeletionRefusal.Unconfirmed -> "Sign in again"
                DeletionRefusal.NoAnswer, DeletionRefusal.NotNow, DeletionRefusal.NotBegun -> "Try again"
            }
            done.clear()
            onNodeWithText(button).performClick()
            why to done.single()
        }
        val expected = listOf(
            DeletionRefusal.NoAnswer to "tries again",
            DeletionRefusal.NotNow to "tries again",
            DeletionRefusal.NewerAppAlone to "updates",
            DeletionRefusal.SignedOut to "signs in",
            DeletionRefusal.Unconfirmed to "signs in",
            DeletionRefusal.NotBegun to "tries again",
        )
        assertEquals(expected, ways)
    }

    @Test
    fun `whoever has data of a deleted account here tries again, and is done once it is gone`() = runComposeUiTest {
        var isStillHere by mutableStateOf(true)
        var isUnderWay by mutableStateOf(false)
        val done = mutableListOf<String>()
        setContent {
            WindmillTheme(Palette.Shell) {
                AccountDeletedPage(LocalDate.of(2027, 1, 24), isStillHere, isUnderWay, { done += "tries again" }, { done += "is done" })
            }
        }
        onNodeWithText("Sign in before Jan 24 to bring it back.").assertIsDisplayed()
        onNodeWithText("Its data is still on this phone.").assertIsDisplayed()
        onNodeWithText("Try again").performClick()

        isUnderWay = true
        waitForIdle()
        onNodeWithText("Deleting…").assertIsNotEnabled()

        isStillHere = false
        isUnderWay = false
        waitForIdle()
        onNodeWithText("Its data is still on this phone.").assertDoesNotExist()
        onNodeWithText("Done").performClick()
        assertEquals(listOf("tries again", "is done"), done)
    }
}
