package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class AccountPageTest {
    @Test
    fun `a second tap signs nobody out while the first is under way`() = runComposeUiTest {
        var leaving by mutableStateOf(Leaving.Not)
        var taps = 0
        setContent {
            WindmillTheme(Palette.Shell) { AccountPage("john@example.com", leaving, onSignOut = { taps += 1 }, onBack = {}) }
        }

        onNodeWithText("Sign out").performClick()
        leaving = Leaving.UnderWay
        waitForIdle()
        onNodeWithText("Sign out").performClick()
        assertEquals(1, taps)

        leaving = Leaving.Refused
        waitForIdle()
        onNodeWithText("Sign out").performClick()
        assertEquals(2, taps)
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
