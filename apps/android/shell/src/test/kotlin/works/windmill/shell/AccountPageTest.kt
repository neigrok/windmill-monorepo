package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.AppleMethod
import works.windmill.core.Provider
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class AccountPageTest {
    @Test
    fun `nothing else is begun while a sign-out is under way`() = runComposeUiTest {
        var leaving by mutableStateOf(Leaving.Not)
        var taps = 0
        var deletions = 0
        setContent {
            WindmillTheme(Palette.Shell) { AccountPage(SignInWays("john@example.com"), leaving, onSignOut = { taps += 1 }, onDelete = { deletions += 1 }, onBack = {}) }
        }

        onNodeWithText("Sign out").performClick()
        leaving = Leaving.UnderWay
        waitForIdle()
        onNodeWithText("Sign out").performClick()
        onNodeWithText("Delete account").performClick()
        assertEquals(1 to 0, taps to deletions)

        leaving = Leaving.Refused
        waitForIdle()
        onNodeWithText("Sign out").performClick()
        onNodeWithText("Delete account").performClick()
        assertEquals(2 to 1, taps to deletions)
    }

    @Test
    fun `a provider is asked about by a tap, and Google that is missing is offered but not while something is under way`() = runComposeUiTest {
        val asked = mutableListOf<Provider>()
        var added = 0
        var isUnderWay by mutableStateOf(false)
        var google by mutableStateOf<String?>("john@example.org")
        setContent {
            val ways = SignInWays(
                "john@example.com",
                google,
                AppleMethod("random@example.net", isHidden = true),
                isUnderWay,
                onRemove = asked::add,
                onAddGoogle = { added += 1 }.takeIf { google == null },
            )
            WindmillTheme(Palette.Shell) { AccountPage(ways, Leaving.Not, onSignOut = {}, onDelete = null, onBack = {}) }
        }

        onNodeWithText("john@example.org", substring = true).performClick()
        onNodeWithText("Hide My Email", substring = true).performClick()
        assertEquals(listOf(Provider.GOOGLE, Provider.APPLE), asked)
        onNodeWithText("random@example.net", substring = true).assertDoesNotExist()

        // Nothing on the row shows what a tap does, so TalkBack says it.
        val says = listOf("john@example.org", "Hide My Email").map { row ->
            onNodeWithText(row, substring = true).fetchSemanticsNode().config[SemanticsActions.OnClick].label
        }
        assertEquals(listOf("Remove Google", "Remove Apple"), says)
        onNodeWithText("Continue with Google").assertDoesNotExist()

        google = null
        waitForIdle()
        onNodeWithText("Continue with Google").performClick()
        isUnderWay = true
        waitForIdle()
        onNodeWithText("Continue with Google").performClick()
        assertEquals(1, added)
    }

    @Test
    fun `whether all of it is backed up is said only once it is known`() = runComposeUiTest {
        var isBackedUp by mutableStateOf<Boolean?>(null)
        setContent {
            WindmillTheme(Palette.Shell) {
                YouPage(Appearance.System, {}, {}, {}, Owner.Person("John Doe", "john@example.com", isBackedUp, onAccount = {}))
            }
        }

        onNodeWithText("John Doe").assertIsDisplayed()
        onNodeWithText("Backed up").assertDoesNotExist()
        onNodeWithText("Not backed up yet").assertDoesNotExist()

        isBackedUp = false
        waitForIdle()
        onNodeWithText("Not backed up yet").assertIsDisplayed()

        isBackedUp = true
        waitForIdle()
        onNodeWithText("Backed up").assertIsDisplayed()
    }
}
