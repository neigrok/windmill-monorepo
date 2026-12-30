package works.windmill.roadmap.folders

import android.content.ClipboardManager
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.runAndroidComposeUiTest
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
import works.windmill.roadmap.does
import works.windmill.roadmap.folder
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.FakeFolder
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.openFolder
import works.windmill.roadmap.rows
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.type

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class FolderGuideTest {
    private val store = RoadmapFake(
        listOf(FakeRoadmap("big", "Big roadmap", listOf(FakeStep("first", "First task")))),
        folders = listOf(FakeFolder("work", "Work", guide = "Weekdays only."), FakeFolder("health", "Health")),
    )
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }

    private val readers = "It’s read first in every roadmap here. Only you and your agents can read it."
    private val guides get() = store.moment.kept.folders.associate { it.name to it.guide }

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

    private fun AndroidComposeUiTest<ComponentActivity>.typeOverWork(words: String) {
        does(act = "Guide", folder("Work, 0 roadmaps"))
        tapSymbol("Edit")
        type(words, "What are you working toward?")
    }

    @Test
    fun `a guide is written from the folder's page or its row, and says where it is read`() = inList {
        openFolder("Health, 0 roadmaps")
        tapSymbol("Open the menu")
        tap("Guide")
        onNodeWithText("No guide yet").assertIsDisplayed()
        tap("Add guide")
        onNodeWithText(readers).assertIsDisplayed()
        onNodeWithContentDescription("Save").assertIsNotEnabled()
        type("Sleep first.", "What are you working toward?")
        tapSymbol("Save")
        onNodeWithText("Sleep first.").assertIsDisplayed()
        onNodeWithText(readers).assertIsDisplayed()
        assertEquals(mapOf("Work" to "Weekdays only.", "Health" to "Sleep first."), guides)

        goBack()
        onNodeWithText("No roadmaps here yet").assertIsDisplayed()
        goBack()
        does(act = "Guide", folder("Work, 0 roadmaps"))
        onNodeWithText("Weekdays only.").assertIsDisplayed()
        goBack()
        assertEquals(listOf("Health, 0 roadmaps", "Work, 0 roadmaps", "Big roadmap | 0 of 1 done"), rows())
    }

    @Test
    fun `an open guide shows what was written elsewhere, goes on with its folder's twin, and closes with the folder`() = inList {
        does(act = "Guide", folder("Work, 0 roadmaps"))
        store.changeFolders { listOf(FakeFolder("elder", "Work", guide = "Evenings only.")) }
        waitForIdle()
        onNodeWithText("Evenings only.").assertIsDisplayed()

        tapSymbol("Edit")
        type("Mornings only.", "What are you working toward?")
        tapSymbol("Save")
        assertEquals(mapOf("Work" to "Mornings only."), guides)

        tapSymbol("Edit")
        store.changeFolders { emptyList() }
        waitForIdle()
        assertEquals(listOf("Big roadmap | 0 of 1 done"), rows())
    }

    @Test
    fun `words over the guide of a folder that is deleted elsewhere can be copied until they are let go`() = inList { restoration ->
        val gone = "The folder was deleted elsewhere. Copy your words to keep them."
        typeOverWork("Mornings only.")
        store.changeFolders { emptyList() }
        waitForIdle()
        onNodeWithText(gone).assertIsDisplayed()
        onNodeWithText(readers).assertDoesNotExist()
        onNodeWithContentDescription("Save").assertDoesNotExist()

        restoration.emulateSaveAndRestore()
        waitForIdle()
        onNodeWithText(gone).assertIsDisplayed()
        onNode(hasSetTextAction() and hasText("Mornings only.")).assertIsDisplayed()
        tapSymbol("Copy")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("Mornings only.", clipboard.primaryClip?.getItemAt(0)?.text)

        tapSymbol("Discard changes")
        tap("Discard")
        assertEquals(listOf("Big roadmap | 0 of 1 done"), rows())
    }

    @Test
    fun `a guide that was not saved stays as it was typed`() = inList {
        typeOverWork("Mornings only.")
        store.writes = false
        tapSymbol("Save")
        onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()
        onNode(hasSetTextAction() and hasText("Mornings only.")).assertIsDisplayed()

        store.writes = true
        tapSymbol("Save")
        onNode(hasContentDescription("Edit")).assertIsDisplayed()
        assertEquals("Mornings only.", guides["Work"])
    }
}
