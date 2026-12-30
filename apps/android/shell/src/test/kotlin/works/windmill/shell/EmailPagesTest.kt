package works.windmill.shell

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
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
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.runAndroidComposeUiTest
import androidx.compose.ui.test.runComposeUiTest
import androidx.compose.ui.test.swipeDown
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.assertFieldInSightOverKeyboard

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

    // On the smallest phone the keyboard leaves less than the form is high.
    @Test
    fun `the button stands whole over the keyboard, and over it the address and why a try failed`() {
        for (textScale in listOf(1f, 2f)) {
            var refusal by mutableStateOf<SignInRefusal?>(null)
            Phone(320, 640, textScale = textScale).hold()
            runAndroidComposeUiTest<ComponentActivity> {
                setContent {
                    WindmillTheme(Palette.Shell) { AddressPage(isSending = false, refusal, onSend = {}, onBack = {}, known = "john@example.com") }
                }
                assertFieldInSightOverKeyboard(height = 260)

                val field = onNode(hasSetTextAction()).fetchSemanticsNode()
                val button = onNodeWithText("Send code").fetchSemanticsNode()
                assertEquals(button.size.height.toFloat(), button.boundsInRoot.height)
                assertEquals(640f - 260 - 16, button.boundsInRoot.bottom)
                assertTrue(field.boundsInRoot.bottom <= button.boundsInRoot.top)

                refusal = SignInRefusal.TooManyCodes
                waitForIdle()
                val why = onNodeWithText("That’s a few codes in a row", substring = true).fetchSemanticsNode()
                assertEquals(why.size.height.toFloat(), why.boundsInRoot.height)
                assertTrue(why.boundsInRoot.bottom <= button.boundsInRoot.top)
            }
        }
    }

    @Test
    fun `what has gone up on a phone's side is reached by scrolling back`() {
        Phone(712, 320).hold()
        runAndroidComposeUiTest<ComponentActivity> {
            setContent {
                WindmillTheme(Palette.Shell) { AddressPage(isSending = false, refusal = null, onSend = {}, onBack = {}) }
            }
            waitForIdle()

            val form = onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange))
            val goneUp = { form.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value() }
            assertTrue(goneUp() > 0)

            form.performTouchInput { swipeDown() }
            waitForIdle()
            assertEquals(0f, goneUp())
            onNodeWithText("Sign in with email").assertIsDisplayed()
        }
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
