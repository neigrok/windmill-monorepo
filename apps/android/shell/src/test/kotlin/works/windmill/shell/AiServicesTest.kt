package works.windmill.shell

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.AiAnswers
import works.windmill.core.AiChoice
import works.windmill.core.AiFeature
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class AiServicesTest {
    private fun ComposeUiTest.switchOf(name: String) = onNode(isToggleable() and hasText(name))

    @Test
    fun `each switch turns its own service, and stands where the answers say and not where it was tapped`() = runComposeUiTest {
        var answers by mutableStateOf(AiAnswers(isCoachOn = false, isTalkOn = true, isEchoesOn = false))
        var refused by mutableStateOf(emptyList<AiFeature>())
        var isUnkept by mutableStateOf(false)
        val turned = mutableListOf<Pair<AiFeature, Boolean>>()
        setContent {
            WindmillTheme(Palette.Shell) { AiServicesPage(answers, refused, isUnkept, { feature, isOn -> turned += feature to isOn }, onBack = {}) }
        }

        switchOf("Coach").assertIsOff().performClick()
        switchOf("Talk").assertIsOn().performClick()
        switchOf("Echoes").assertIsOff().performClick()
        assertEquals(listOf(AiFeature.COACH to true, AiFeature.TALK to false, AiFeature.ECHOES to true), turned)
        switchOf("Coach").assertIsOff()

        answers = AiAnswers(isCoachOn = true, isTalkOn = true, isEchoesOn = false)
        waitForIdle()
        switchOf("Coach").assertIsOn()
        onNodeWithText(UNKEPT).assertDoesNotExist()

        isUnkept = true
        waitForIdle()
        onNodeWithText(UNKEPT).assertIsDisplayed()

        isUnkept = false
        refused = listOf(AiFeature.COACH, AiFeature.ECHOES)
        waitForIdle()
        onNodeWithText(UNKEPT).assertDoesNotExist()
        onNodeWithText("Your account couldn’t save your choice for Coach. It counts only on this phone.").assertIsDisplayed()
        onNodeWithText("Your account couldn’t save your choice for echoes. They may still be on there. Try again later.").assertIsDisplayed()

        answers = AiAnswers(isCoachOn = true, isTalkOn = true, isEchoesOn = true)
        waitForIdle()
        onNodeWithText("Your account couldn’t save your choice for echoes. They may still be off there. Try again later.").assertIsDisplayed()
    }

    @Test
    fun `You names the services that are on, and says Off where none is`() = runComposeUiTest {
        var answers by mutableStateOf(AiAnswers(isCoachOn = true, isTalkOn = false, isEchoesOn = true))
        var opened = 0
        setContent {
            WindmillTheme(Palette.Shell) { YouPage(Appearance.System, {}, {}, {}, aiServices = AiServicesDoor(answers) { opened += 1 }) }
        }

        onNodeWithText("Coach, Echoes").assertIsDisplayed()
        answers = AiAnswers(isCoachOn = false, isTalkOn = false, isEchoesOn = false)
        waitForIdle()
        onNode(hasText("AI services") and hasText("Off")).assertIsDisplayed().performClick()
        assertEquals(1, opened)
    }

    @Test
    fun `Coach and Talk are put off, and echoes are left off`() = runComposeUiTest {
        var feature by mutableStateOf(AiFeature.COACH)
        val chosen = mutableListOf<AiChoice>()
        setContent { WindmillTheme(Palette.Shell) { AiQuestion(feature, isUnkept = false, chosen::add) } }

        onNodeWithText("Turn on Coach?").assertIsDisplayed()
        onNodeWithText("Turn on").performClick()
        onNodeWithText("Not now").performClick()

        feature = AiFeature.TALK
        waitForIdle()
        onNodeWithText("Turn on Talk?").assertIsDisplayed()
        onNodeWithText("Not now").performClick()

        feature = AiFeature.ECHOES
        waitForIdle()
        onNodeWithText("Turn on echoes?").assertIsDisplayed()
        onNodeWithText("Not now").assertDoesNotExist()
        onNodeWithText("Leave off").performClick()
        assertEquals(listOf(AiChoice.TURN_ON, AiChoice.NOT_NOW, AiChoice.NOT_NOW, AiChoice.LEAVE_OFF), chosen)
    }

    @Test
    fun `the policy opens where it names the services, and a phone that has nothing to open it with says so`() = runComposeUiTest {
        val opened = mutableListOf<String>()
        var hasBrowser = false
        val browser = object : UriHandler {
            override fun openUri(uri: String) {
                require(hasBrowser)
                opened += uri
            }
        }
        setContent {
            CompositionLocalProvider(LocalUriHandler provides browser) { WindmillTheme(Palette.Shell) { PolicyLink() } }
        }

        onNodeWithText("Privacy policy").performClick()
        onNodeWithText("No app here opens this link.").assertIsDisplayed()

        hasBrowser = true
        onNodeWithText("Privacy policy").performClick()
        onNodeWithText("No app here opens this link.").assertDoesNotExist()
        assertEquals(listOf("https://windmill.works/privacy.html#processors"), opened)
    }

    private companion object {
        const val UNKEPT = "Your choice couldn’t be saved. Try again."
    }
}
