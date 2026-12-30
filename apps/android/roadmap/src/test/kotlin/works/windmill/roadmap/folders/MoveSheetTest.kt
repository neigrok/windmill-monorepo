@file:OptIn(ExperimentalTestApi::class)

package works.windmill.roadmap.folders

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.runAndroidComposeUiTest
import androidx.compose.ui.test.swipeRight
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
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.closeSheet
import works.windmill.roadmap.does
import works.windmill.roadmap.kept.FakeFolder
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.openFolder
import works.windmill.roadmap.rows
import works.windmill.roadmap.tap
import works.windmill.roadmap.type
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
class MoveSheetTest {
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap("big", "Big roadmap", listOf(FakeStep("first", "First task"))),
            FakeRoadmap("small", "Small roadmap", listOf(FakeStep("only", "Only task")), folder = "work"),
        ),
        folders = listOf(FakeFolder("work", "Work"), FakeFolder("health", "Health")),
    )
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }

    private val filed get() = store.moment.roadmaps.associate { it.title to it.folder }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inList(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work)) }
            }
            waitForIdle()
            tap("Big roadmap")
            tap("All roadmaps…")
            steps(restoration)
        }

    // What there is to choose from, with a tick before the one that is chosen.
    private fun AndroidComposeUiTest<ComponentActivity>.choices(): List<String> =
        onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Role))
            .fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .map { row ->
                val name = row.config[SemanticsProperties.Text].joinToString { it.text }
                if (row.config[SemanticsProperties.Selected]) "✓ $name" else name
            }

    private fun AndroidComposeUiTest<ComponentActivity>.askToMove(roadmap: String) = does(act = "Move to folder", roadmap)

    private fun AndroidComposeUiTest<ComponentActivity>.choose(folder: String) {
        onNode(hasText(folder) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Role) and hasClickAction()).performTouchInput { down(center); up() }
        wait(seconds = 1)
    }

    @Test
    fun `a roadmap is moved from its menu, by a swipe and with TalkBack, and out of every folder again`() = inList {
        onNode(hasText("Big roadmap") and hasClickAction()).performTouchInput { longClick() }
        waitForIdle()
        tap("Move to folder")
        assertEquals(listOf("Health", "Work", "✓ No folder"), choices())
        choose("Work")
        assertEquals(emptyList<String>(), choices())
        assertEquals(listOf("Health, 0 roadmaps", "Work, 2 roadmaps"), rows())

        openFolder("Work, 2 roadmaps")
        onNode(hasText("Big roadmap") and hasClickAction()).performTouchInput { swipeRight() }
        waitForIdle()
        assertEquals(listOf("Health", "✓ Work", "No folder"), choices())
        choose("Health")
        assertEquals(listOf("Small roadmap | 0 of 1 done"), rows())

        askToMove("Small roadmap")
        choose("No folder")
        onNodeWithText("No roadmaps here yet").assertIsDisplayed()
        assertEquals(mapOf("Big roadmap" to "health", "Small roadmap" to null), filed)
    }

    @Test
    fun `the folder that a roadmap is in already closes the sheet and asks nothing of the store`() = inList {
        store.writes = false
        askToMove("Big roadmap")
        choose("No folder")
        assertEquals(emptyList<String>(), choices())
        onNodeWithText("That wasn’t saved. Try again.").assertDoesNotExist()

        askToMove("Big roadmap")
        choose("Work")
        onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()
    }

    @Test
    fun `two that are moved before the store has answered are both moved`() = inList {
        val answered = CompletableDeferred<Unit>()
        store.held = answered
        askToMove("Big roadmap")
        choose("Health")
        openFolder("Work, 1 roadmap")
        askToMove("Small roadmap")
        choose("Health")
        assertEquals(mapOf("Big roadmap" to null, "Small roadmap" to "work"), filed)

        answered.complete(Unit)
        waitForIdle()
        assertEquals(mapOf("Big roadmap" to "health", "Small roadmap" to "health"), filed)
    }

    @Test
    fun `a new folder is made with the roadmap in it, once it has a name of its own, and what was typed outlives the app`() =
        inList { restoration ->
            askToMove("Big roadmap")
            tap("New folder…")
            tap("Cancel")
            assertEquals(listOf("Health", "Work", "✓ No folder"), choices())

            tap("New folder…")
            type("work", "Name")
            tap("Create")
            onNodeWithText("You already have a folder named Work.").assertIsDisplayed()

            type("Reading", "Name")
            restoration.emulateSaveAndRestore()
            onNode(hasSetTextAction() and hasText("Reading")).assertIsDisplayed()
            assertEquals(listOf("Health", "Work", "✓ No folder"), choices())

            tap("Create")
            wait(seconds = 1)
            onNode(hasSetTextAction()).assertDoesNotExist()
            assertEquals(emptyList<String>(), choices())
            assertEquals(listOf("Health, 0 roadmaps", "Reading, 1 roadmap", "Work, 1 roadmap"), rows())
        }

    @Test
    fun `a sheet that is put away moves nothing`() = inList {
        askToMove("Big roadmap")
        closeSheet()

        assertEquals(emptyList<String>(), choices())
        assertEquals(null, filed["Big roadmap"])
    }

    @Test
    fun `a roadmap that is deleted elsewhere takes its sheet with it, and the folder that is named for it is made empty`() = inList {
        askToMove("Big roadmap")
        tap("New folder…")
        type("Reading", "Name")
        val big = store.moment.roadmaps.first()
        store.change { it - big }
        wait(seconds = 1)
        assertEquals(emptyList<String>(), choices())

        tap("Create")
        assertEquals(listOf("Health, 0 roadmaps", "Reading, 0 roadmaps", "Work, 1 roadmap"), rows())
    }

    @Test
    fun `a roadmap that is back after it was gone does not bring its sheet with it`() = inList {
        askToMove("Big roadmap")
        val big = store.moment.roadmaps.first()
        store.change { it - big }
        wait(seconds = 1)

        store.change { it + big }
        wait(seconds = 1)
        assertEquals(listOf("Big roadmap | 0 of 1 done"), rows().filter { "Big" in it })
        assertEquals(emptyList<String>(), choices())
    }

    // The sheet shows the folders as they are read, and the phone may hear of one that is gone only as it writes.
    @Test
    fun `a folder that is deleted elsewhere is not chosen any more, and whoever has chosen it is told`() = inList {
        askToMove("Big roadmap")
        store.changeFolders { folders -> folders.filter { it.id != "health" } }
        waitForIdle()
        assertEquals(listOf("Work", "✓ No folder"), choices())

        store.refusal = Refusal.FolderGone
        choose("Work")
        assertEquals(emptyList<String>(), choices())
        onNodeWithText("The folder was deleted elsewhere.").assertIsDisplayed()
        assertEquals(null, filed["Big roadmap"])
    }
}
