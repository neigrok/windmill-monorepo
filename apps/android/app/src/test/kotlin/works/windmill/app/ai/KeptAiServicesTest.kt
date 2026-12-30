package works.windmill.app.ai

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowDialog
import works.windmill.app.ArrivalKeeper
import works.windmill.app.BrokenStores
import works.windmill.app.KeptAiAsk
import works.windmill.app.NoTraining
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.StoredArrival
import works.windmill.app.UpdateKeeper
import works.windmill.app.Windmill
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.core.AiAnswers
import works.windmill.core.AiAsk
import works.windmill.core.AiChoice
import works.windmill.core.AiFeature
import works.windmill.core.AiUse
import works.windmill.core.AppEvent
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.waitUntilSo
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The switches and the question as a person meets them, over the app's own file.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class KeptAiServicesTest {
    @get:Rule
    val folder = TemporaryFolder()

    private object NoNetwork : Network {
        override suspend fun send(request: ServiceRequest): ServiceAnswer? = null

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val phone = phoneDevice(folder.root) { }
        val told = mutableListOf<AppEvent>()
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val ai = AiAnswersKeeper(phone, phone.Lane(), NoNetwork, vault, told::add, scope)
        val account = AccountKeeper(phone, NoNetwork, vault, { }, { }, BrokenStores(phone, { }, scope), { }, ai::readAgain, scope)
        val signIn = SignInKeeper(AccountDoors(NoNetwork) { }, account, UpdateKeeper(phone, NoTraining(), { }, scope), ArrivalKeeper(StoredArrival(phone), { }, scope), { }, scope)
        val remembered = remembersNothing()
    }

    private fun played(shows: @Composable (App) -> Unit, uses: ComposeUiTest.(App, CoroutineScope) -> Unit) = runEmptyComposeUiTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val app = App(scope)
        app.activity.get().setContent { shows(app) }

        uses(app, scope)
        scope.cancel()
        app.activity.close()
    }

    private fun ComposeUiTest.tap(words: String) {
        val button = hasText(words) and hasClickAction()
        waitUntilSo { onAllNodes(button).fetchSemanticsNodes().isNotEmpty() }
        onNode(button).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.isShown(words: String) = onAllNodes(hasText(words)).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun `the row and its page are there with an account and without one, and a switch is said in You at once`() {
        val pages = Pages(Page.You)

        played({ Windmill(pages, it.remembered, {}, {}, {}, signIn = it.signIn, aiAnswers = it.ai) }) { app, scope ->
            scope.launch { app.account.resume() }
            waitUntilSo { app.account.whose != null }
            waitForIdle()
            tap("AI services")
            onNode(isToggleable() and hasText("Coach")).assertIsOff().performClick()
            waitUntilSo { app.ai.answers?.isCoachOn == true }
            onNode(isToggleable() and hasText("Coach")).performClick()
            waitUntilSo { app.ai.answers?.isCoachOn == false }
            runOnIdle { pages.back() }

            scope.launch { app.account.signIn(OpenedSession("John Doe", Credential("one"), name = "John", email = "john@example.com")) }
            waitUntilSo { app.account.whose is Whose.Persons && isShown("AI services") }
            assertTrue(isShown("Off"))

            tap("AI services")
            onNode(isToggleable() and hasText("Coach")).assertIsOff().performClick()
            waitUntilSo { app.ai.answers?.isCoachOn == true }
            waitForIdle()
            onNode(isToggleable() and hasText("Coach")).assertIsOn()

            runOnIdle { pages.back() }
            waitUntilSo { onAllNodes(hasText("AI services") and hasText("Coach")).fetchSemanticsNodes().isNotEmpty() }
        }
    }

    @Test
    fun `Turn on closes the question once it is kept, and a second quick tap is no second answer`() {
        val ask = AiAsk(AiFeature.COACH, isBlocking = false)
        val chosen = mutableListOf<AiChoice>()

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.SEND_TO_COACH, ask, chosen::add) } }) { app, scope ->
            waitUntilSo { isShown("Turn on") }
            val turnOn = onNode(hasText("Turn on") and hasClickAction()).fetchSemanticsNode().config[SemanticsActions.OnClick]
            runOnIdle { repeat(2) { turnOn.action?.invoke() } }
            waitUntilSo { !isShown("Turn on Coach?") }

            // The answers are kept one after another, so this one is kept after whatever the taps have asked for.
            val last = scope.launch { app.ai.turn(AiFeature.TALK, isOn = false) }
            waitUntilSo { last.isCompleted }
            assertEquals(listOf(AiChoice.TURN_ON), chosen)
            assertEquals(AiAnswers(isCoachOn = true, isTalkOn = false, isEchoesOn = false), app.ai.answers)
            assertEquals(1, app.told.count { it == AppEvent.AiConsentShown(AiFeature.COACH) })
        }
    }

    @Test
    fun `a question goes with what waited for it, and rises again when it is asked once more`() {
        val coach = AiAsk(AiFeature.COACH, isBlocking = false)
        var ask by mutableStateOf<AiAsk?>(coach)

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.SEND_TO_COACH, ask) { ask = null } } }) { app, _ ->
            tap("Not now")
            waitUntilSo { !isShown("Turn on Coach?") }

            runOnIdle { ask = coach }
            waitUntilSo { isShown("Turn on Coach?") }
            assertEquals(2, app.told.count { it == AppEvent.AiConsentShown(AiFeature.COACH) })

            runOnIdle { ask = null }
            waitUntilSo { !isShown("Turn on Coach?") }
        }
    }

    @Test
    fun `a Turn on that cannot be kept leaves the question with a line that says so, and Coach stays off`() {
        val ask = AiAsk(AiFeature.COACH, isBlocking = false)
        val chosen = mutableListOf<AiChoice>()
        File(folder.root, "backed_up/stores/phone").mkdirs()
        File(folder.root, "backed_up/stores/phone/phone.db").writeText("Original entity ".repeat(100))

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.SEND_TO_COACH, ask, chosen::add) } }) { app, _ ->
            tap("Turn on")
            waitUntilSo { isShown("Your choice couldn’t be saved. Try again.") }

            assertTrue(isShown("Turn on Coach?"))
            assertEquals(emptyList<AiChoice>(), chosen)
            assertEquals(null, app.ai.answers)
        }
    }

    @Test
    fun `Back or a tap beside it puts Coach's question away, and the one that the journal waits under stays and does not move`() {
        val coach = AiAsk(AiFeature.COACH, isBlocking = false)
        val echoes = AiAsk(AiFeature.ECHOES, isBlocking = true)
        val chosen = mutableListOf<AiChoice>()

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.SEND_TO_COACH, coach, chosen::add) } }) { app, _ ->
            waitUntilSo { isShown("Turn on Coach?") }
            pressBack()
            waitUntilSo { !isShown("Turn on Coach?") }
            assertEquals(listOf(AiChoice.DISMISSED), chosen)
            assertFalse(shadowOf(app.activity.get()).isTaskMovedToBack)
        }
        chosen.clear()

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.OPEN_JOURNAL, echoes, chosen::add) } }) { app, _ ->
            waitUntilSo { isShown("Turn on echoes?") }
            pressBack()
            waitUntilSo { shadowOf(app.activity.get()).isTaskMovedToBack }

            val question = onNode(hasText("Turn on echoes?"))
            val stood = question.fetchSemanticsNode().boundsInRoot
            tapBeside()
            assertEquals(stood, question.fetchSemanticsNode().boundsInRoot)

            question.performTouchInput {
                down(center)
                repeat(4) { moveBy(Offset(0f, 100f)) }
            }
            waitForIdle()
            assertEquals(stood, question.fetchSemanticsNode().boundsInRoot)
            question.performTouchInput { up() }

            assertTrue(isShown("Turn on echoes?"))
            assertEquals(emptyList<AiChoice>(), chosen)
        }
        chosen.clear()

        played({ WindmillTheme(Palette.Shell) { KeptAiAsk(it.ai, AiUse.SEND_TO_COACH, coach, chosen::add) } }) { _, _ ->
            waitUntilSo { isShown("Turn on Coach?") }
            tapBeside()
            waitUntilSo { !isShown("Turn on Coach?") }
            assertEquals(listOf(AiChoice.DISMISSED), chosen)
        }
    }

    private fun ComposeUiTest.tapBeside() {
        onNode(isDialog()).performTouchInput { click(Offset(centerX, 1f)) }
        waitForIdle()
    }

    // A sheet has a window of its own, and Android sends Back to the one in front.
    @Suppress("DEPRECATION")
    private fun ComposeUiTest.pressBack() {
        runOnIdle { ShadowDialog.getLatestDialog().onBackPressed() }
        waitForIdle()
    }
}
