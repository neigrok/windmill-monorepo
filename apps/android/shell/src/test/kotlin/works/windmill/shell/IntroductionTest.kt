package works.windmill.shell

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class IntroductionTest {
    @Test
    @Config(qualifiers = "bn")
    fun `TalkBack counts the pages in one kind of digits, where a language has its own as well`() = runComposeUiTest {
        setContent { WindmillTheme(Palette.Shell) { Introduction(onDone = {}) } }

        onNodeWithText("পরবর্তী").performClick()

        onNodeWithContentDescription("4টির মধ্যে 2 নম্বর পাতা").assertExists()
    }
}
