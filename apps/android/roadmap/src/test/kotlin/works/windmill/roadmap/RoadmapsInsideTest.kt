package works.windmill.roadmap

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelected
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class RoadmapsInsideTest {
    private val big = FakeRoadmap(
        "big",
        "Big roadmap",
        listOf(
            FakeStep("one", "First task"),
            FakeStep("map", "Small tasks", opens = OpenedRoadmap("small", "Small roadmap", Counts(0, 2))),
        ),
    )
    private val small = FakeRoadmap(
        "small",
        "Small roadmap",
        listOf(
            FakeStep("one", "Only task"),
            FakeStep("deep", "Deep tasks", opens = OpenedRoadmap("deep", "Deep roadmap", Counts(0, 1))),
        ),
    )
    private val deep = FakeRoadmap("deep", "Deep roadmap", listOf(FakeStep("one", "Deepest task")))
    private var store = RoadmapFake(listOf(big, small, deep))

    // Another one is what the app has after Android has ended it.
    private var work by mutableStateOf<RoadmapWork?>(null)

    private fun newWork() = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    private fun opened(step: String) = store.steps("big").single { it.id == step }.opens?.id

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            work = newWork()
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, work?.let { Roadmap(store.moment, it) }) }
            }
            waitForIdle()
            steps(restoration)
        }

    @Test
    fun `Back leads out of three roadmaps through each as it was left, after Android has ended the app too`() =
        inRoom { restoration ->
            tap("Big roadmap")
            tap("Find a step")
            type("small", "Find a step")
            tap("Small tasks")
            tap("Open roadmap")
            onNodeWithText("Only task").assertIsDisplayed()

            does("Open roadmap", "Deep tasks")
            onNodeWithText("Deepest task").assertIsDisplayed()
            tapSymbol("Show Graph")
            onNodeWithText("0 of 1 done").assertIsDisplayed()

            runOnUiThread { work = newWork() }
            restoration.emulateSaveAndRestore()
            waitForIdle()
            onNodeWithText("Deep roadmap").assertIsDisplayed()

            goBack()
            onNodeWithText("Only task").assertIsDisplayed()
            does("Open roadmap", "Deep tasks")
            onNodeWithContentDescription("Show Board").assertIsDisplayed()
            goBack()
            goBack()
            onNodeWithText("Open roadmap").assertIsDisplayed()
            goBack()
            onNode(hasText("small") and hasSetTextAction()).assertIsDisplayed()
            goBack()
            onNodeWithText("First task").assertIsDisplayed()
        }

    @Test
    fun `a title tells which roadmaps lead here, and leads back to any of them`() = inRoom {
        does("Open roadmap", "Small tasks")
        does("Open roadmap", "Deep tasks")

        tap("Deep roadmap")
        onNode(hasText("Small roadmap") and hasClickAction()).assertIsDisplayed()
        onNodeWithText("All roadmaps…").assertDoesNotExist()
        tap("Big roadmap")
        onNodeWithText("First task").assertIsDisplayed()

        tap("Big roadmap")
        onNodeWithText("All roadmaps…").assertIsDisplayed()
    }

    @Test
    fun `the map leads into a roadmap, and is there again after it with the step still chosen`() = inRoom {
        val map = hasContentDescription("Graph, ", substring = true)
        val chosen = hasContentDescription("Small tasks, ", substring = true) and hasClickAction() and !hasAnyAncestor(map)
        does("Open in Graph", "Small tasks")
        onNode(chosen).performSemanticsAction(SemanticsActions.OnLongClick)
        waitForIdle()
        tap("Open roadmap")
        onNodeWithText("Small roadmap").assertIsDisplayed()
        onNode(chosen).assertDoesNotExist()

        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
        onNode(chosen).assertIsDisplayed()
    }

    @Test
    fun `a ring of roadmaps is walked once, and says that it is never done`() {
        val back = FakeStep("back", "Back again", opens = OpenedRoadmap("big", "Big roadmap", state = OpenedState.LoopsBack))
        store = RoadmapFake(listOf(big, small.copy(steps = listOf(back))))

        inRoom {
            does("Open roadmap", "Small tasks")
            onNodeWithText("Loops back").assertIsDisplayed()

            tap("Back again")
            onNodeWithText("A loop with Small roadmap: this never completes. Detach one side.").assertIsDisplayed()
            onNodeWithText("Open roadmap").assertDoesNotExist()
        }
    }

    @Test
    fun `a roadmap is attached at a tap, one that leads back says how, and None detaches it`() {
        val leading = FakeRoadmap("leading", "Leading roadmap", listOf(FakeStep("up", opens = OpenedRoadmap("big"))))
        store = RoadmapFake(listOf(big, small, leading, deep.copy(under = "small")))

        inRoom {
            tap("First task")
            tapSymbol("Open the menu")
            tap("Edit details")
            tap("Roadmap")
            onNodeWithText("Opens this roadmap").assertIsDisplayed()
            onNodeWithText("This roadmap").assertIsDisplayed()
            onNode(hasText("Leading roadmap") and hasClickAction()).assertDoesNotExist()
            onNodeWithText("Deep roadmap").assertDoesNotExist()

            tapSymbol("Show all")
            tap("Deep roadmap")
            assertEquals("deep", opened("one"))
            closeSheet()
            tap("Open roadmap")
            onNodeWithText("Deepest task").assertIsDisplayed()
            goBack()

            tapSymbol("Open the menu")
            tap("Edit details")
            tap("Roadmap")
            onNode(isSelected() and hasText("Deep roadmap")).assertIsDisplayed()
            onNodeWithText("Deep roadmap stays. This step becomes ordinary.").assertIsDisplayed()
            tap("None")
            assertNull(opened("one"))
            closeSheet()
            onNodeWithText("Complete").assertIsDisplayed()
        }
    }

    @Test
    fun `a person is told that they have no other roadmaps only once all of them are here, and sees one that comes later`() {
        store = RoadmapFake(listOf(big), awaits = Awaits.Answers)
        inRoom {
            tap("First task")
            tapSymbol("Open the menu")
            tap("Edit details")
            tap("Roadmap")
            onNodeWithText("This roadmap").assertIsDisplayed()
            onNodeWithText("You have no other roadmaps yet.").assertDoesNotExist()

            store.wait(null)
            waitForIdle()
            onNodeWithText("You have no other roadmaps yet.").assertIsDisplayed()

            store.change { it + small }
            waitForIdle()
            onNodeWithText("Small roadmap").assertIsDisplayed()
            onNodeWithText("You have no other roadmaps yet.").assertDoesNotExist()

            // The app tells once that its list is behind, until that is read. The fake tells it after every change.
            assertEquals(2, store.listings)
        }
    }

    @Test
    fun `a new step sees a roadmap that comes while its own is chosen`() = inRoom {
        tapSymbol("New step")
        tap("Lands in Up next")
        tap("Roadmap")
        onNodeWithText("Late roadmap").assertDoesNotExist()

        store.change { it + FakeRoadmap("late", "Late roadmap", listOf(FakeStep("late"))) }
        waitForIdle()
        onNodeWithText("Late roadmap").assertIsDisplayed()
        assertEquals(1, store.listings)
    }

    @Test
    fun `where the roadmap is gone another is chosen from the step's page, which a refusal leaves open`() {
        val gone = FakeStep("map", "Small tasks", opens = OpenedRoadmap("gone", state = OpenedState.Missing))
        store = RoadmapFake(listOf(big.copy(steps = listOf(gone)), small))

        inRoom {
            tap("Small tasks")
            onNodeWithText("This roadmap can’t be found. Choose another, or detach it.").assertIsDisplayed()
            tap("Choose roadmap")

            store.refusal = Refusal.OpensThisRoadmap
            tap("Small roadmap")
            onNodeWithText("Opens this roadmap").assertIsDisplayed()
            assertEquals("gone", opened("map"))

            store.refusal = null
            tap("Small roadmap")
            assertEquals("small", opened("map"))
            onNodeWithText("Open roadmap").assertIsDisplayed()
            onNodeWithText("Details").assertDoesNotExist()
        }
    }
}
