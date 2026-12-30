package works.windmill.roadmap.cover

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.runAndroidComposeUiTest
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
import org.robolectric.shadows.ShadowToast
import works.windmill.design.over.ReportTrouble
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapReport
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.type

// What a reader does against somebody else's roadmap, and against the person who made it.
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
class ObjectionsTest {
    private val original = FakeRoadmap("original", "Original roadmap", listOf(FakeStep("big", "Big task", seat = 0f to 0f)))
    private val store = RoadmapFake(emptyList())
    private var seat by mutableStateOf(SharingSeat(isSignedIn = true))
    private var timesLeft = 0

    @Before
    fun `the empty activity is known, and someone shows a roadmap`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")

        store.shared.known["original"] = original
    }

    // Each time is as after the page was left and its link was tapped again.
    private fun linked(roadmap: String = "original", steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val work = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))
            setContent {
                WindmillTheme(Palette.Roadmap) {
                    LinkedRoadmap(
                        "https://windmill.works/t/$roadmap",
                        Roadmap(store.moment, work, sharing = seat),
                        onClose = {},
                        onLeave = { timesLeft += 1 },
                    )
                }
            }
            waitForIdle()
            steps()
        }

    private fun AndroidComposeUiTest<ComponentActivity>.stands(words: String) = onNodeWithText(words).assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.isGone(words: String) = onNodeWithText(words).assertDoesNotExist()

    // The rows of the menu that stands open, from its top.
    private fun AndroidComposeUiTest<ComponentActivity>.menu(): List<String> {
        val rows = hasAnyAncestor(isPopup()) and hasClickAction() and SemanticsMatcher.keyIsDefined(SemanticsProperties.Text)
        return onAllNodes(rows).fetchSemanticsNodes().map { row -> row.config[SemanticsProperties.Text].joinToString { it.text } }
    }

    private fun AndroidComposeUiTest<ComponentActivity>.choose(act: String) {
        tap("Original roadmap")
        tap(act)
    }

    @Test
    fun `whoever is blocked is so after a question, and the page is left with a line that says it once`() {
        linked {
            choose("Block this person")
            stands("Block this person?")
            tap("Cancel")
            isGone("Block this person?")
            assertEquals(emptyList<String>(), store.shared.blocked)

            val answer = CompletableDeferred<Unit>()
            store.shared.held = answer
            choose("Block this person")
            tap("Block")
            tap("Cancel")
            stands("Block this person?")
            assertEquals(0 to 0, timesLeft to ShadowToast.shownToastCount())

            answer.complete(Unit)
            waitForIdle()
            assertEquals(listOf("original"), store.shared.blocked)
            assertEquals(1 to 1, timesLeft to ShadowToast.shownToastCount())
            assertEquals("You blocked this person", ShadowToast.getTextOfLatestToast())
        }
    }

    @Test
    fun `the link that somebody was blocked by leads to the way back, and any other of theirs says nothing of it`() {
        store.shared.blocked += "original"

        linked("another") {
            stands("This roadmap can’t be opened")
            isGone("Unblock")
        }
        linked {
            stands("You blocked this person")
            store.shared.blockEnd = BlockEnd.NotDone
            tap("Unblock")
            stands("Couldn’t unblock this person. Try again.")
            stands("You blocked this person")

            store.shared.blockEnd = null
            tap("Unblock")
            stands("Original roadmap")
            isGone("You blocked this person")
        }

        // Nobody is asked about a block of whoever is signed out.
        store.shared.blocked += "original"
        seat = SharingSeat()
        linked {
            stands("This roadmap can’t be opened")
            isGone("Unblock")
        }
        assertEquals(0 to 0, timesLeft to ShadowToast.shownToastCount())
    }

    @Test
    fun `a block that is not done leaves the roadmap as it was and says why`() {
        val reasons = mapOf(
            BlockEnd.NotDone to "Couldn’t block this person. Try again.",
            BlockEnd.NoConnection to "This needs a connection.",
            BlockEnd.NoRoom to "You’ve blocked as many people as you can. Unblock someone first.",
        )

        for ((end, words) in reasons) linked {
            store.shared.blockEnd = end
            choose("Block this person")
            tap("Block")
            stands(words)
            isGone("Block this person?")
            stands("Shared roadmap · 0 of 1 done")
        }
        assertEquals(0 to 0, timesLeft to ShadowToast.shownToastCount())
    }

    @Test
    fun `an account blocks and anybody reports`() {
        val signIns = mutableListOf<SharingWish>()
        seat = SharingSeat(onSignIn = signIns::add)

        linked {
            choose("Block this person")
            assertEquals(listOf(SharingWish.Block), signIns)
            isGone("Block this person?")

            choose("Report roadmap")
            tap("Send")
            assertEquals(listOf(RoadmapReport("original", "")), store.shared.reports)

            // The account that was signed in asks for its person again.
            seat = SharingSeat(isSignedIn = true, onSignIn = signIns::add)
            store.shared.blockEnd = BlockEnd.SignedOut
            choose("Block this person")
            tap("Block")
            assertEquals(listOf(SharingWish.Block, SharingWish.Block), signIns)
        }
    }

    @Test
    fun `a report that did not come through keeps what was typed, and one that did is thanked for once`() = linked {
        store.shared.trouble = ReportTrouble.NoConnection
        choose("Report roadmap")
        type("It copies mine.", field = "What’s wrong? (optional)")
        tap("Send")
        stands("It copies mine.")
        stands("Reporting needs a connection.")

        store.shared.trouble = null
        tap("Send")
        isGone("Report this roadmap")
        stands("Thanks. Windmill got your report.")
        assertEquals(listOf(RoadmapReport("original", "It copies mine.")), store.shared.reports)

        // The next one begins empty.
        choose("Report roadmap")
        isGone("It copies mine.")
        isGone("Reporting needs a connection.")
    }

    @Test
    fun `one that may be the person's own has neither in its menu, and both come once it is known to be somebody else's`() {
        store.wait(Awaits.Answers)

        linked {
            mainClock.advanceTimeBy(11_000)
            tap("Original roadmap")
            assertEquals(listOf("Find a step"), menu())

            store.wait(null)
            waitForIdle()
            assertEquals(listOf("Find a step", "Report roadmap", "Block this person"), menu())
        }

        // It was one of theirs.
        store.wait(Awaits.Answers)
        linked {
            mainClock.advanceTimeBy(11_000)
            store.change { it + original }
            waitForIdle()
            tap("Original roadmap")
            assertEquals(emptyList<String>(), menu().filter { it in listOf("Report roadmap", "Block this person") })
            onNodeWithContentDescription("New step").assertIsDisplayed()
        }
    }
}
