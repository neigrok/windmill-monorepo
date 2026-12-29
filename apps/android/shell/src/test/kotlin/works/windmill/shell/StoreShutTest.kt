package works.windmill.shell

import androidx.compose.material3.Text
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class StoreShutTest {
    @Test
    @Config(qualifiers = "w640dp-h240dp", fontScale = 2f)
    fun `each tap tries again, and a low window with the largest text still reaches it`() = runComposeUiTest {
        var tries = 0
        setContent {
            WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = { tries += 1 }, menu = { Text("Journal") }) }
        }

        repeat(2) { onNodeWithText("Try again").performScrollTo().performClick() }

        assertEquals(2, tries)
        onNodeWithText("Journal").assertIsDisplayed()
    }
}
