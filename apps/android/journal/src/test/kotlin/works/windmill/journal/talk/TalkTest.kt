package works.windmill.journal.talk

import android.content.ComponentName
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher.Companion.keyNotDefined
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import java.time.Duration
import java.time.LocalDate
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.core.SpokenPage
import works.windmill.core.SpokenRange
import works.windmill.core.TalkAnswer
import works.windmill.core.TalkListening
import works.windmill.core.TalkPhase
import works.windmill.core.TalkSentence
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.DayPage
import works.windmill.journal.Deletion
import works.windmill.journal.EarlierPages
import works.windmill.journal.JournalPage
import works.windmill.journal.LookingBack
import works.windmill.journal.Pages
import works.windmill.journal.PlayedEchoes
import works.windmill.journal.Saved
import works.windmill.journal.Tonight
import works.windmill.journal.Writing
import works.windmill.journal.litWords

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class TalkTest {
    private val tonight = LocalDate.of(2026, 10, 4)
    private val talk = PlayedTalk()

    private object KeptPages : Pages {
        override val maxBytes = 200

        override suspend fun save(day: LocalDate, words: String, over: String) = Saved.Made(words)

        override suspend fun delete(day: LocalDate) = true
    }

    private object NoPages : EarlierPages {
        override val count = 0

        override fun page(at: Int): DayPage = throw IndexOutOfBoundsException(at)
    }

    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val deletion = Deletion(KeptPages, scope)
    private val writing = Writing(Tonight(DayPage(tonight, "Big task"), offersHint = false, isFirstOpen = false, showsNote = false), KeptPages, scope)

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun onPage(
        writing: Writing = this.writing,
        isWaiting: Boolean = false,
        steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit,
    ) = runAndroidComposeUiTest<ComponentActivity> {
        setContent {
            WindmillTheme(Palette.Journal) {
                val lookingBack = remember { LookingBack(PlayedEchoes(), scope) }
                JournalPage(writing, deletion, NoPages, lookingBack, activity!!.window, isWaiting = isWaiting, talk = talk) {}
            }
        }
        waitForIdle()
        steps()
    }

    private val AndroidComposeUiTest<ComponentActivity>.key
        get() = onNodeWithContentDescription("Talk. Writes what you say on today’s page.")

    private fun AndroidComposeUiTest<ComponentActivity>.edit(): EditText {
        fun find(view: View): EditText? = when (view) {
            is EditText -> view
            is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { find(view.getChildAt(it)) }
            else -> null
        }
        return checkNotNull(find(activity!!.window.decorView))
    }

    @Test
    fun `a finger that taps presses as it lands, and its take runs until Stop`() = onPage {
        key.performTouchInput { down(center) }
        waitForIdle()
        assertEquals(listOf("press"), talk.acts)

        key.performTouchInput { up() }
        talk.listens("Big task")
        waitForIdle()
        key.assertDoesNotExist()
        onNodeWithContentDescription("Write").assertDoesNotExist()
        onNodeWithContentDescription("Stop").performClick()
        assertEquals(listOf("press", "end"), talk.acts)
    }

    @Test
    fun `a finger that holds ends the take as it lifts, unless it has risen to the lock or the system took it away to ask`() = onPage {
        fun hold(rise: Float) {
            key.performTouchInput { down(center) }
            mainClock.advanceTimeBy(600)
            key.performTouchInput { moveBy(Offset(0f, -rise)) }
        }

        hold(40f)
        key.performTouchInput { up() }
        waitForIdle()
        assertEquals(listOf("press", "held", "end"), talk.acts)

        talk.acts.clear()
        hold(70f)
        key.performTouchInput { up() }
        waitForIdle()
        assertEquals(listOf("press", "held", "locked"), talk.acts)

        talk.acts.clear()
        hold(0f)
        talk.isAsking = true
        key.performTouchInput { cancel() }
        waitForIdle()
        assertEquals(listOf("press", "held"), talk.acts)
    }

    @Test
    fun `a finger rises only once it holds, and what is locked stays so until it lifts`() {
        val finger = TalkFinger()
        finger.touch()
        val steps = listOf({ finger.rise(1f) }, finger::hold, { finger.rise(0.5f) }, { finger.rise(1f) }, { finger.rise(0.2f) })
        val stood = steps.map { step ->
            step()
            finger.stand to finger.risen
        }

        val holds = TalkFinger.Stand.Holds
        val locked = TalkFinger.Stand.Locked to 1f
        assertEquals(listOf(TalkFinger.Stand.Taps to 0f, holds to 0f, holds to 0.5f, locked, locked), stood)
        assertFalse(finger.lift())
    }

    @Test
    fun `whoever presses without a finger taps`() = onPage {
        key.performSemanticsAction(SemanticsActions.OnClick)
        mainClock.advanceTimeBy(600)

        assertEquals(listOf("press"), talk.acts)
    }

    @Test
    fun `nobody presses while the page waits for an answer`() = onPage(isWaiting = true) {
        key.assertIsNotEnabled()
    }

    @Test
    fun `whoever writes has done with what Talk said`() = onPage {
        talk.says(TalkSentence.MicrophoneOff)
        waitForIdle()
        onNodeWithContentDescription("Write").performClick()
        waitForIdle()

        assertEquals(listOf("dismiss"), talk.acts)
        onNodeWithText("The microphone is off for Windmill.").assertDoesNotExist()
    }

    @Test
    fun `a page that somebody has spoken to is not told how to begin`() {
        val first = Tonight(DayPage(tonight, ""), offersHint = true, isFirstOpen = true, showsNote = true)
        val unknown = first.copy(offersHint = false, isFirstOpen = false, showsNote = false)
        val writing = Writing(unknown, KeptPages, scope)

        onPage(writing) {
            talk.listens("")
            waitForIdle()
            runOnUiThread { writing.invited(first) }
            assertEquals(false to Writing.FirstOpen.Over, writing.offersHint to writing.firstOpen)
        }
    }

    @Test
    fun `a press that is looked into is said to connect`() = onPage {
        talk.shown = PlayedTalk.shown().copy(isChecking = true)
        waitForIdle()
        onNodeWithContentDescription("Connecting…").assertExists()

        talk.shown = PlayedTalk.shown()
        waitForIdle()
        onNodeWithContentDescription("Connecting…").assertDoesNotExist()
    }

    @Test
    fun `the page says what is spoken while nobody types, and TalkBack hears only what stays`() = onPage {
        talk.listens("Big task", unsettled = " and more")
        waitForIdle()
        val heard = edit().createAccessibilityNodeInfo().text.toString()
        assertEquals("Big task and more" to "Big task", edit().text.toString() to heard)
        assertFalse(edit().isEnabled)

        // What was said has settled, and still nobody typed it.
        talk.listens("Big task and more", unsettled = " tasks")
        waitForIdle()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        assertEquals("Big task and more tasks" to "Big task", edit().text.toString() to writing.words)

        writing.arrived(DayPage(tonight, "Big task and more tasks"))
        talk.shown = PlayedTalk.shown(TalkPhase.ENDED, answer = TalkAnswer.Added)
        waitForIdle()
        assertEquals("Big task and more tasks", edit().text.toString())
        onNodeWithContentDescription("Added to today").assertExists()
    }

    @Test
    fun `how long Talk listens is read to whoever touches the line, and not said by itself each second`() = onPage {
        talk.time = 65_000UL
        talk.listens("Big task")
        waitForIdle()
        val isNotSaid = keyNotDefined(SemanticsProperties.ContentDescription) and keyNotDefined(SemanticsProperties.StateDescription)
        onNodeWithText("Listening, 1 minute, 5 seconds").assert(isNotSaid)

        talk.time = 541_000UL
        mainClock.advanceTimeBy(300)
        onNodeWithText("Listening, 59 seconds left").assert(isNotSaid)

        talk.shown = PlayedTalk.shown(TalkPhase.ENDING)
        waitForIdle()
        onNodeWithContentDescription("Finishing…").assertExists()
    }

    @Test
    fun `what Talk says stays until it is followed, and a question waits for the finger to lift`() = onPage {
        talk.says(TalkSentence.MicrophoneOff)
        waitForIdle()
        mainClock.advanceTimeBy(60_000)
        onNodeWithText("The microphone is off for Windmill.").assertExists()
        onNodeWithText("Open Settings").performClick()
        waitForIdle()
        assertEquals(listOf("open Settings", "dismiss"), talk.acts)

        talk.acts.clear()
        key.performTouchInput { down(center) }
        talk.shown = PlayedTalk.shown(answer = TalkAnswer.AsksToSignIn)
        waitForIdle()
        assertEquals(listOf("press"), talk.acts)
        key.performTouchInput { up() }
        waitForIdle()
        assertEquals(listOf("press", "open SignIn", "dismiss"), talk.acts)
    }

    @Test
    fun `a take ends as its page is covered, and as the room is left`() = onPage {
        talk.listens("Big task")
        waitForIdle()
        runOnUiThread { deletion.ask(tonight) }
        waitForIdle()
        assertEquals(listOf("end"), talk.acts)

        talk.acts.clear()
        runOnUiThread { activity!!.setContentView(View(activity)) }
        waitForIdle()
        assertEquals(listOf("end", "dismiss"), talk.acts)
    }

    @Test
    fun `a press that led away goes on by itself, but not under what stands over the page`() = onPage {
        runOnUiThread { deletion.ask(tonight) }
        talk.goesOn = true
        waitForIdle()
        assertEquals(listOf("end"), talk.acts)

        runOnUiThread { deletion.cancel() }
        waitForIdle()
        assertEquals(listOf("end", "press"), talk.acts)
    }

    @Test
    fun `the time goes up until the last minute, and then says what is left`() {
        val listening = TalkListening(1_000UL, 541_000UL, 601_000UL, 0U.toUByte(), 0UL)
        val shown = listOf(1_000UL, 66_999UL, 540_999UL, 541_000UL, 600_001UL, 700_000UL).map { TakeTime.at(it, listening) }

        assertEquals(listOf("0:00", "1:05", "8:59", "1:00", "0:01", "0:00"), shown.map(TakeTime::shown))
        assertEquals(listOf(false, false, false, true, true, true), shown.map(TakeTime::isLeft))
        assertEquals("1 minute, 5 seconds", shown[1].spoken(Locale.ENGLISH))
        assertEquals("1 minute", shown[3].spoken(Locale.ENGLISH))
        assertEquals("0 seconds", shown[5].spoken(Locale.ENGLISH))
    }

    @Test
    fun `the words of a take are lit only on the page that it left`() {
        val page = SpokenPage("Big task and more", "Big task and more", emptyList(), SpokenRange(8U, 17U))
        val added = PlayedTalk.shown(TalkPhase.ENDED, page = page, answer = TalkAnswer.Added)
        val says = PlayedTalk.shown(TalkPhase.ENDED, page = page, answer = TalkAnswer.Says(TalkSentence.MicrophoneOff, isLit = false))

        val lit = listOf(added to "Big task and more", added to "Big task and more!", says to "Big task and more").map { (shown, words) -> shown.litWords(words) }
        assertEquals(listOf(8..16, null, null), lit)
    }
}
