package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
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
class AppleQuestionsTest {
    @Test
    fun `each question offers its own answers, and none while an account is being made`() = runComposeUiTest {
        val given = mutableListOf<String>()
        val answers = AppleAnswers({ given += "own" }, { given += "new" }, { given += "Apple" }, { given += "email" })
        var question by mutableStateOf<AppleQuestion>(AppleQuestion.Whose)
        var isCreating by mutableStateOf(false)
        setContent { WindmillTheme(Palette.Shell) { Asked(question, isCreating, refusal = null, answers) } }

        onNodeWithText("Use my account").performClick()
        onNodeWithText("Create account").performClick()

        question = AppleQuestion.NoAccount("john@example.com")
        waitForIdle()
        onNodeWithText("john@example.com", substring = true).assertIsDisplayed()
        onNodeWithText("Try another email").performClick()

        question = AppleQuestion.Again
        waitForIdle()
        onNodeWithText("Continue with Apple").performClick()
        onNodeWithText("Continue with email").performClick()
        assertEquals(listOf("own", "new", "own", "Apple", "email"), given)

        question = AppleQuestion.Whose
        isCreating = true
        waitForIdle()
        onNodeWithText("Use my account").assertIsNotEnabled()
        onNodeWithText("Create account").assertIsNotEnabled()
    }

    @Test
    fun `the doors rest while a walk to Apple is brought to its end, and say why the last one came to nothing`() = runComposeUiTest {
        val gone = mutableListOf<String>()
        var isFinishing by mutableStateOf(true)
        var refusal by mutableStateOf<SignInRefusal?>(null)
        setContent {
            val doors = SignInDoors({ gone += "email" }, { gone += "Apple" }, isFinishing, refusal)
            WindmillTheme(Palette.Shell) { Offer(SignInOffer.PickUp, isOffline = false, doors) }
        }
        onNodeWithText("Continue with Apple").performClick()
        onNodeWithText("Continue with email").assertIsNotEnabled()
        assertEquals(emptyList<String>(), gone)

        isFinishing = false
        refusal = SignInRefusal.AppleFailed
        waitForIdle()
        onNodeWithText("Couldn’t continue with Apple. Try again, or use email instead.").assertIsDisplayed()
        onNodeWithText("Continue with Apple").performClick()
        onNodeWithText("Continue with email").performClick()
        assertEquals(listOf("Apple", "email"), gone)
    }

    @Test
    fun `the address of an account that is there promises no new one`() = runComposeUiTest {
        var use by mutableStateOf(CodeUse.SignIn)
        setContent {
            WindmillTheme(Palette.Shell) { AddressPage(isSending = false, refusal = null, onSend = {}, onBack = {}, use = use) }
        }
        val promise = "New here? This also creates your account."
        onNodeWithText(promise).assertIsDisplayed()

        use = CodeUse.AppleAccount
        waitForIdle()
        onNodeWithText("Your Windmill email").assertIsDisplayed()
        onNodeWithText(promise).assertDoesNotExist()
    }
}
