@file:OptIn(ExperimentalTestApi::class)

package works.windmill.gym.sharing

import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowDialog
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.log.LogFake
import works.windmill.gym.log.LogWork
import works.windmill.gym.log.Logs
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts

@RunWith(RobolectricTestRunner::class)
class WorkoutLinkSheetTest {
    private val program = ProgramFake(emptyList())
    private val rack = WorkoutFake(program)
    private val log = LogFake(program)
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val links = LinksFake(log.today.plusDays(30).atTime(18, 0).atZone(ZoneId.systemDefault()).toInstant())
    private val work by lazy { LinkWork(links, scope) }
    private var signIns = 0
    private var seat by mutableStateOf(LinkSeat("John Doe", onSignIn = { signIns++ }))

    private val anyone = "Anyone with the link can read this workout.\nIncludes set notes.\nLinks last 30 days. End sharing anytime."
    private val until =
        "Anyone who has this link can read this one workout. It stops working on Sun, Nov 22, and revoking it kills it immediately."
    private val nobody = "Anyone still holding it gets nothing. You can make a new one whenever you like."

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inLog(steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) = runAndroidComposeUiTest<ComponentActivity> {
        val programWork = ProgramWork(program, scope)
        val workoutWork = WorkoutWork(rack, scope)
        val logWork = LogWork(log, scope)

        setContent {
            WindmillTheme(Palette.Gym) {
                val workouts = Workouts(rack.open, workoutWork, rack.isRead)
                GymRoom(menu = {}, Gym(program.program, programWork, workouts, Logs(log.log, logWork, WorkoutSharing(work, seat))))
            }
        }
        tap("The log")
        steps()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.share() {
        tap("Lower B")
        onNodeWithContentDescription("Share this workout").performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.closeSheet() {
        runOnIdle { ShadowDialog.getLatestDialog().onBackPressed() }
        waitForIdle()
    }

    // Of the sheet: its title, all that it says, and what can be tapped.
    private fun AndroidComposeUiTest<ComponentActivity>.told(): List<String> {
        val titles = listOf("Share this workout", "The link is live", "The link is dead")
        val title = onAllNodes(isHeading()).fetchSemanticsNodes().flatMap { it.config.getOrNull(SemanticsProperties.Text).orEmpty() }
        val said = onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
            .fetchSemanticsNodes().sortedBy { it.boundsInRoot.top }.flatMap { it.config[SemanticsProperties.Text] }
        val acts = listOf("Sign in to share", "Get a link", "Try again", "Copy link", "Share", "Revoke the link").filter {
            onAllNodes((hasText(it) or hasContentDescription(it)) and hasClickAction()).fetchSemanticsNodes().isNotEmpty()
        }

        return title.map { it.text }.filter(titles::contains) + said.map { it.text } + acts
    }

    @Test
    fun `a link is made, handed on, copied and ended, and after that there can be another`() = inLog {
        share()
        assertEquals(listOf("Share this workout", anyone, "Get a link"), told())

        tap("Get a link")
        assertEquals(listOf("The link is live", until, "Copy link", "Share", "Revoke the link"), told())
        onNodeWithText("https://windmill.works/#/gym/shared/link-1").assertIsDisplayed()

        tap("Share")
        val asked = shadowOf(activity).nextStartedActivity
        val sent = checkNotNull(asked.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java))
        assertEquals(
            listOf(Intent.ACTION_SEND, "text/plain", "https://windmill.works/#/gym/shared/link-1", null),
            listOf(sent.action, sent.type, sent.getStringExtra(Intent.EXTRA_TEXT), sent.getStringExtra(Intent.EXTRA_TITLE)),
        )

        tap("Copy link")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        waitUntil { clipboard.primaryClip != null }
        waitForIdle()
        assertEquals("https://windmill.works/#/gym/shared/link-1", clipboard.primaryClip?.getItemAt(0)?.text)
        val copied = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Copied")
        onNode(hasContentDescription("Copy link") and hasClickAction() and copied).assertIsDisplayed()

        tap("Revoke the link")
        assertEquals(listOf("The link is dead", nobody, "Get a link"), told())
        tap("Get a link")
        onNodeWithText("https://windmill.works/#/gym/shared/link-2").assertIsDisplayed()
        onNodeWithText("Copy link").assertIsDisplayed()

        val calls = listOf("make legs of John Doe", "revoke legs of John Doe", "make legs of John Doe")
        assertEquals(calls, links.asked)
    }

    @Test
    fun `what stands against a link is said, and the link stands as it did`() = inLog {
        share()

        val troubles = listOf(LinkTrouble.NoWorkout, LinkTrouble.NoConnection, LinkTrouble.Failed)
        val beforeOne = troubles.map {
            links.trouble = it
            tap(if (it == troubles.first()) "Get a link" else "Try again")
            told()
        }
        links.trouble = null
        tap("Try again")
        assertEquals(listOf("The link is live", until, "Copy link", "Share", "Revoke the link"), told())
        val whileLive = troubles.map {
            links.trouble = it
            tap("Revoke the link")
            told()
        }

        val notMade = listOf(
            "On this phone, not yet on your account.",
            "Sharing needs a connection. The link wasn’t made.",
            "the log didn’t answer — the link wasn’t made",
        )
        val stillLive = listOf(
            "On this phone, not yet on your account.",
            "Sharing needs a connection. The link is still live.",
            "the log didn’t answer — the link is still live",
        )
        assertEquals(notMade.map { listOf("Share this workout", anyone, it, "Try again") }, beforeOne)
        assertEquals(stillLive.map { listOf("The link is live", until, it, "Copy link", "Share", "Revoke the link") }, whileLive)
    }

    @Test
    fun `whoever has no account is led to one, and what one account was told is nothing to the next`() = inLog {
        val john = seat
        val nobody = LinkSeat(account = null, onSignIn = { signIns++ })
        seat = nobody
        share()
        assertEquals(listOf("Share this workout", anyone, "Sign in to share"), told())
        tap("Sign in to share")
        assertEquals(1, signIns)

        seat = LinkSeat(account = null, isCovered = true)
        waitForIdle()
        assertEquals(emptyList<String>(), told())

        seat = john
        waitForIdle()
        tap("Get a link")
        assertEquals("The link is live", told().first())

        seat = nobody
        waitForIdle()
        assertEquals(listOf("Share this workout", anyone, "Sign in to share"), told())
        seat = LinkSeat("Jane Doe")
        waitForIdle()
        assertEquals(listOf("Share this workout", anyone, "Get a link"), told())
    }

    @Test
    fun `a session that the service takes no more leads to a sign-in, and the link is asked for once more by the person alone`() = inLog {
        share()
        links.trouble = LinkTrouble.SignedOut
        tap("Get a link")

        assertEquals(1, signIns)
        assertEquals(listOf("make legs of John Doe"), links.asked)
        assertEquals(listOf("Share this workout", anyone, "Get a link"), told())
    }

    @Test
    fun `an answer to a sheet that was closed says nothing on the next one, which starts anew`() = inLog {
        share()
        links.answersOnce = CompletableDeferred()
        tap("Get a link")
        closeSheet()
        assertEquals(emptyList<String>(), told())

        runOnIdle { runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() } }
        waitForIdle()
        onNodeWithText("Free workout").performTouchInput { longClick() }
        waitForIdle()
        tap("Share this workout")
        links.answersOnce?.complete(Unit)
        waitForIdle()
        assertEquals(listOf("Share this workout", anyone, "Get a link"), told())

        tap("Get a link")
        assertEquals(listOf("make legs of John Doe", "make closed of John Doe"), links.asked)
    }
}
