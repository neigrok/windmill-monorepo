package works.windmill.roadmap.cover

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.runAndroidComposeUiTest
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import java.time.Instant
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
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.wait

@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
class LinkedRoadmapTest {
    private val original = FakeRoadmap(
        "original",
        "Original roadmap",
        listOf(
            FakeStep("big", "Big task", "How the big task is done.", doneAt = Instant.parse("2030-01-31T08:00:00Z"), seat = 0f to 0f),
            FakeStep("small", "Small task", "What the small task is.", after = setOf("big"), seat = 0f to 100f),
        ),
    )
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap("own", "Own roadmap", listOf(FakeStep("only", "Only task"))),
            FakeRoadmap("deep", "Deep roadmap", listOf(FakeStep("one")), under = "own"),
        ),
    )
    private var seat by mutableStateOf(SharingSeat(isSignedIn = true))
    private val signIns = mutableListOf<SharingWish>()

    // Another one is what the app has after Android has ended it.
    private var work by mutableStateOf(newWork())

    private fun newWork() = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    @Before
    fun `the empty activity is known, and someone shows a roadmap`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")

        store.shared.known["original"] = original
    }

    private fun linked(address: String, steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { LinkedRoadmap(address, Roadmap(store.moment, work, sharing = seat), onClose = {}) }
            }
            waitForIdle()
            steps(restoration)
        }

    private val map = hasContentDescription("Graph, ", substring = true)

    private fun AndroidComposeUiTest<ComponentActivity>.stands(words: String) = onNodeWithText(words).assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.isGone(words: String) = onNodeWithText(words).assertDoesNotExist()

    // Whatever changes a step: a ring, an act of TalkBack's, a menu under a held finger.
    private fun AndroidComposeUiTest<ComponentActivity>.waysToChange(): Int {
        val holdsActs = SemanticsMatcher("holds acts") { it.config.getOrNull(SemanticsActions.CustomActions).orEmpty().isNotEmpty() }
        val isHeld = SemanticsMatcher.keyIsDefined(SemanticsActions.OnLongClick)
        return onAllNodes(isToggleable() or holdsActs or isHeld).fetchSemanticsNodes().size
    }

    @Test
    fun `somebody else's roadmap is read as a map, as a list and step by step, and nobody changes it there`() =
        linked("https://windmill.works/t/original") {
            stands("Original roadmap")
            stands("Shared roadmap · 1 of 2 done")
            onNode(map).assertIsDisplayed()
            onNodeWithContentDescription("New step").assertDoesNotExist()

            tapSymbol("Show Board")
            stands("Up next")
            assertEquals(0, waysToChange())
            onNodeWithContentDescription("New step").assertDoesNotExist()

            tap("Small task")
            stands("What the small task is.")
            assertEquals(0, waysToChange())
            onNodeWithContentDescription("Open the menu").assertDoesNotExist()
            goBack()
            stands("Up next")

            // Its owner goes on.
            store.shared.known["original"] = original.copy(title = "Big roadmap", steps = original.steps.map { it.copy(doneAt = Instant.EPOCH) })
            waitForIdle()
            stands("Big roadmap")
            stands("Shared roadmap · 2 of 2 done")
            stands("Fork roadmap")

            // One that a step owns is copied with the roadmap of that step alone.
            store.shared.known["original"] = original.copy(title = "Small roadmap", under = "other")
            waitForIdle()
            stands("Small roadmap")
            isGone("Fork roadmap")

            tapSymbol("Show Graph")
            assertEquals(emptySet<String>(), store.onGraph)
        }

    @Test
    fun `a link to a step opens on it once, also after Android has ended the app`() =
        linked("https://windmill.works/t/original#/app/original?step=small") { restoration ->
            stands("What the small task is.")
            goBack()
            onNode(map).assertIsDisplayed()

            runOnUiThread { work = newWork() }
            restoration.emulateSaveAndRestore()
            waitForIdle()
            onNode(map).assertIsDisplayed()
        }

    @Test
    fun `one of the person's own opens as in its room, at the step, and one inside another opens where it stands`() {
        linked("https://windmill.works/t/deep") { stands("Own roadmap") }

        linked("https://windmill.works/t/own#/app/own?step=only") {
            stands("Only task")
            onNodeWithContentDescription("Open the menu").assertIsDisplayed()
            goBack()
            stands("Own roadmap")
            onNodeWithContentDescription("New step").assertIsDisplayed()

            // Deleted there, it is not somebody else's now.
            store.change { emptyList() }
            waitForIdle()
            isGone("This roadmap can’t be opened")
        }

        store.change { listOf(FakeRoadmap("own", "Own roadmap", listOf(FakeStep("only", "Only task")))) }
        store.onGraph += "own"
        linked("https://windmill.works/t/own") {
            onNode(map).assertIsDisplayed()
            tapSymbol("Show Board")
            assertEquals(emptySet<String>(), store.onGraph)
        }
        assertEquals(emptyList<String>(), store.shared.followed)
    }

    @Test
    fun `while the person's own roadmaps come it is not taken for somebody else's until ten seconds are over`() {
        store.wait(Awaits.Answers)

        linked("https://windmill.works/t/original") {
            isGone("Original roadmap")
            mainClock.advanceTimeBy(9_000)
            isGone("Original roadmap")
            mainClock.advanceTimeBy(2_000)
            stands("Original roadmap")

            store.change { it + original }
            waitForIdle()
            onNodeWithContentDescription("New step").assertIsDisplayed()
        }
    }

    @Test
    fun `a copy takes the place of what it was made from, once it is here and however long that takes`() = linked("https://windmill.works/t/original") {
        store.shared.end = ForkEnd.Unknown
        tap("Fork roadmap")
        stands("Couldn’t fork this roadmap. Try again.")
        store.shared.end = null
        tap("Fork roadmap")
        wait(seconds = 1)
        stands("Forking…")
        assertEquals(listOf("roadmap 1", "roadmap 1"), store.shared.asked.map { it.copyId })

        mainClock.advanceTimeBy(60_000)
        waitForIdle()
        stands("Forking…")
        store.change { it + original.copy(id = "roadmap 1", title = "Copied roadmap") }
        wait(seconds = 1)
        stands("Copied roadmap")
        onNodeWithContentDescription("New step").assertIsDisplayed()
        assertEquals(emptyList<String>(), store.shared.lookedAt)
    }

    @Test
    fun `whoever asks for a copy again is told again that it could not be made`() = linked("https://windmill.works/t/original") {
        store.shared.end = ForkEnd.Unknown
        repeat(2) {
            tap("Fork roadmap")
            stands("Couldn’t fork this roadmap. Try again.")
            mainClock.advanceTimeBy(20_000)
            isGone("Couldn’t fork this roadmap. Try again.")
        }
    }

    @Test
    fun `a copy that comes while its person is away takes its place as they come back, however long that was`() =
        linked("https://windmill.works/t/original") {
            tap("Fork roadmap")
            stands("Forking…")

            val phone = activity!!.lifecycle as LifecycleRegistry
            runOnUiThread { phone.currentState = Lifecycle.State.CREATED }
            mainClock.advanceTimeBy(60_000)
            runOnUiThread { phone.currentState = Lifecycle.State.RESUMED }
            store.change { it + original.copy(id = "roadmap 1", title = "Copied roadmap") }
            wait(seconds = 1)
            stands("Copied roadmap")
            onNodeWithContentDescription("New step").assertIsDisplayed()
        }

    @Test
    fun `whoever is signed out signs in to copy it, and to open what they cannot see`() {
        seat = SharingSeat(onSignIn = signIns::add)

        linked("https://windmill.works/t/original") {
            tap("Fork roadmap")
            assertEquals(listOf(SharingWish.Fork), signIns)

            // Its owner takes it back.
            store.shared.known -= "original"
            waitForIdle()
            stands("This roadmap can’t be opened")
            tap("Sign in")
            assertEquals(listOf(SharingWish.Fork, SharingWish.Open), signIns)

            seat = SharingSeat(isSignedIn = true)
            waitForIdle()
            stands("This roadmap can’t be opened")
            isGone("Sign in")
        }
    }

    @Test
    fun `what stands in the way of a roadmap is said, and an address of none says so`() {
        store.shared.known["original"] = original.copy(awaits = Awaits.Network)
        linked("https://windmill.works/t/original") {
            stands("Needs a connection")
            store.shared.known["original"] = original.copy(isRead = false)
            waitForIdle()
            stands("Couldn’t load this roadmap")

            seat = SharingSeat()
            store.shared.known["original"] = original.copy(awaits = Awaits.Update)
            waitForIdle()
            stands("This roadmap can’t be opened")
            stands("Update Windmill to continue.")
            isGone("Sign in")
        }

        linked("https://windmill.works/privacy") { stands("This roadmap can’t be opened") }
    }
}
