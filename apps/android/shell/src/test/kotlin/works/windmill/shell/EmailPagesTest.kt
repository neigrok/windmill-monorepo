package works.windmill.shell

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class EmailPagesTest {
    @Test
    fun `an address is sent once it can be one, without the spaces around it`() = runComposeUiTest {
        val sent = mutableListOf<String>()
        setContent {
            WindmillTheme(Palette.Shell) { AddressPage(isSending = false, refusal = null, onSend = sent::add, onBack = {}) }
        }

        onNode(hasSetTextAction()).performTextInput("john")
        onNodeWithText("Send code").assertIsNotEnabled()

        onNode(hasSetTextAction()).performTextReplacement(" john@example.com ")
        onNodeWithText("Send code").assertIsEnabled().performClick()
        assertEquals(listOf("john@example.com"), sent)
    }

    @Test
    fun `a code is told as it stands in the field, pasted with spaces or in the digits of Bengali`() = runComposeUiTest {
        val told = mutableListOf<String>()
        val keyboard = object : SoftwareKeyboardController {
            override fun show() = Unit

            override fun hide() {
                told += "no keyboard"
            }
        }
        setContent {
            CompositionLocalProvider(LocalSoftwareKeyboardController provides keyboard) {
                WindmillTheme(Palette.Shell) {
                    CodePage("john@example.com", 0, isChecking = false, refusal = null, onCode = told::add, onDone = { told += "done" }, {}, {}, {})
                }
            }
        }

        onNode(hasSetTextAction()).performTextInput("12345")
        waitForIdle()
        onNode(hasSetTextAction()).performTextInput("6")
        waitForIdle()
        onNode(hasSetTextAction()).performTextReplacement("654 321")
        waitForIdle()
        onNode(hasSetTextAction()).performTextReplacement("১২৩৪৫৬")
        waitForIdle()
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        assertEquals(listOf("", "12345", "123456", "654321", "123456", "done", "no keyboard"), told)
    }

    @Test
    fun `a wrong code keeps its digits, and no other is sent while the time runs`() = runComposeUiTest {
        var refusal by mutableStateOf<SignInRefusal?>(null)
        var resendsIn by mutableStateOf(9)
        var resent = 0
        setContent {
            WindmillTheme(Palette.Shell) {
                CodePage("john@example.com", resendsIn, isChecking = false, refusal, onCode = {}, onDone = {}, onResend = { resent += 1 }, {}, {})
            }
        }
        onNode(hasSetTextAction()).performTextInput("123456")

        refusal = SignInRefusal.WrongCode
        waitForIdle()
        onNode(hasSetTextAction()).assertTextContains("123456")
        onNodeWithText("Resend code in 0:09").assertIsDisplayed()

        resendsIn = 0
        waitForIdle()
        onNodeWithText("Resend code").performClick()
        assertEquals(1, resent)
    }
}
