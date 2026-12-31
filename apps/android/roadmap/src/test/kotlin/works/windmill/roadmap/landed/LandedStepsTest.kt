package works.windmill.roadmap.landed

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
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
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.Meeting
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class LandedStepsTest {
    private val big = FakeRoadmap(
        "big",
        "Big roadmap",
        listOf(FakeStep("one", "First task"), FakeStep("new", "New task", after = setOf("one")), FakeStep("last", "Last task")),
    )
    private val small = FakeRoadmap("small", "Small roadmap", listOf(FakeStep("only", "Only task")))
    private val linked =
        Meeting.Follows(listOf("two"), listOf("Second task"), listOf("First task"), madeAt = Instant.parse("2030-01-20T12:00:00Z"))
    private val follows = LandedStep("new", "New task", linked)
    private val cameBack = LandedStep("last", "Last task", Meeting.CameBack)

    private val store = RoadmapFake(listOf(big, small))
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }
    private val screen = object : WindowInfo {
        override var isWindowFocused by mutableStateOf(true)
    }

    private val followsNow = "New task synced · it now follows First task"
    private val isBack = "Last task is back · you edited it while it was removed elsewhere"
    private val whyItFollows = "Second task was deleted on another device before it synced, so this step now follows First task."

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) = runAndroidComposeUiTest<ComponentActivity> {
        setContent {
            CompositionLocalProvider(LocalWindowInfo provides screen) {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work)) }
            }
        }
        waitForIdle()
        steps()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.land(vararg landed: LandedStep) {
        runOnIdle { store.land("big", *landed) }
        waitForIdle()
    }

    // On the Graph.
    private fun AndroidComposeUiTest<ComponentActivity>.select(step: String) {
        onNode(hasContentDescription("$step, ", substring = true) and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    // What the foot tells aloud, and the plus where it rests.
    private fun AndroidComposeUiTest<ComponentActivity>.foot(): List<String> {
        val isSaid = SemanticsMatcher("is said by itself") { it.config.getOrNull(SemanticsProperties.LiveRegion) == LiveRegionMode.Polite }
        val told = onAllNodes(isSaid and hasClickAction()).fetchSemanticsNodes().map { it.config[SemanticsProperties.ContentDescription].single() }
        val plus = onAllNodes(hasContentDescription("New step")).fetchSemanticsNodes().map { "New step" }
        return told + plus
    }

    private fun AndroidComposeUiTest<ComponentActivity>.passes(seconds: Int) {
        mainClock.advanceTimeBy(seconds * 1_000L)
        waitForIdle()
    }

    @Test
    fun `the foot tells of one step after the other, each for six seconds, and then rests`() = inRoom {
        assertEquals(listOf("New step"), foot())

        land(follows, cameBack)
        assertEquals(listOf(followsNow), foot())
        assertEquals(listOf(follows), store.cleared)
        passes(seconds = 5)
        assertEquals(listOf(followsNow), foot())

        passes(seconds = 1)
        assertEquals(listOf(isBack), foot())
        assertEquals(listOf(follows, cameBack), store.cleared)
        passes(seconds = 6)
        assertEquals(listOf("New step"), foot())
    }

    @Test
    fun `the Graph tells it over the step that is selected, and a tap opens the page that says why`() = inRoom {
        tapSymbol("Show Graph")
        select("First task")
        land(follows)
        assertEquals(listOf(followsNow), foot())

        tapSymbol(followsNow)
        onNodeWithText("Made on this phone on Jan 20, 2030. $whyItFollows").assertIsDisplayed()

        // Its dot, and the foot, which has the selected step again.
        goBack()
        assertEquals(emptyList<String>(), foot())
        assertEquals(2, onAllNodes(hasContentDescription("First task", substring = true)).fetchSemanticsNodes().size)
    }

    @Test
    fun `a step that is selected while the foot tells has the foot, and what waits is told once it is let go or the Board shows`() = inRoom {
        val alsoBack = LandedStep("one", "First task", Meeting.CameBack)
        tapSymbol("Show Graph")
        land(follows, cameBack, alsoBack)
        assertEquals(listOf(followsNow), foot())

        select("First task")
        passes(seconds = 1)
        assertEquals(2, onAllNodes(hasContentDescription("First task", substring = true)).fetchSemanticsNodes().size)
        assertEquals(listOf(emptyList<String>(), listOf(follows)), listOf(foot(), store.cleared))

        goBack()
        assertEquals(listOf(listOf(isBack), listOf(follows, cameBack)), listOf(foot(), store.cleared))

        select("First task")
        passes(seconds = 1)
        assertEquals(emptyList<String>(), foot())
        tapSymbol("Show Board")
        assertEquals(listOf("First task is back · you edited it while it was removed elsewhere"), foot())
    }

    @Test
    fun `the page of the step that the foot tells of ends its telling, opened from its row too`() = inRoom {
        land(follows)
        tap("New task")
        onNodeWithText("Made on this phone on Jan 20, 2030. $whyItFollows").assertIsDisplayed()

        goBack()
        assertEquals(listOf("New step"), foot())
    }

    @Test
    fun `what a step's page has said the foot does not tell, and the page says it until the roadmap is left`() = inRoom {
        tap("New task")
        land(follows.copy(meeting = linked.copy(madeAt = null)))
        onNodeWithText(whyItFollows).assertIsDisplayed()
        assertEquals(1, store.cleared.size)

        goBack()
        assertEquals(listOf("New step"), foot())
        tap("New task")
        onNodeWithText(whyItFollows).assertIsDisplayed()

        goBack()
        tap("Big roadmap")
        tap("All roadmaps…")
        tap("Small roadmap")
        tap("Small roadmap")
        tap("All roadmaps…")
        tap("Big roadmap")
        tap("New task")
        onNodeWithText(whyItFollows).assertDoesNotExist()
    }

    @Test
    fun `nothing is told while a search holds the foot or something lies over the page`() = inRoom {
        val untold = emptyList<LandedStep>()
        tap("Big roadmap")
        tap("Find a step")
        land(follows)
        assertEquals(listOf(emptyList<String>(), untold), listOf(foot(), store.cleared))

        screen.isWindowFocused = false
        goBack()
        assertEquals(listOf(listOf("New step"), untold), listOf(foot(), store.cleared))

        screen.isWindowFocused = true
        waitForIdle()
        assertEquals(listOf(listOf(followsNow), listOf(follows)), listOf(foot(), store.cleared))
    }

    @Test
    fun `several steps that went before it, and one that nobody named, are told of in one list`() = inRoom {
        tap("New task")
        land(follows.copy(meeting = linked.copy(removed = listOf("Second task", null), followed = listOf("First task", "Last task"))))
        val why = "Second task and Untitled step were deleted on another device before it synced, so this step now follows First task and Last task."
        onNodeWithText("Made on this phone on Jan 20, 2030. $why").assertIsDisplayed()
    }
}
