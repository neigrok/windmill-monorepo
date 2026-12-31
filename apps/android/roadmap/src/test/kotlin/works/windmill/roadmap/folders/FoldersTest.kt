package works.windmill.roadmap.folders

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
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
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.does
import works.windmill.roadmap.folder
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.FakeFolder
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.openFolder
import works.windmill.roadmap.rows
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.type

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class FoldersTest {
    private val roadmaps = listOf(
        FakeRoadmap("loose", "Loose roadmap", listOf(FakeStep("only", "Only task"))),
        FakeRoadmap("big", "Big roadmap", listOf(FakeStep("first", "First task")), folder = "work"),
        FakeRoadmap("coming", null, emptyList(), awaits = Awaits.Answers, folder = "work"),
    )
    private val folders = listOf(FakeFolder("work", "Work"), FakeFolder("health", "Health"))
    private var store = RoadmapFake(roadmaps, folders = folders)
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work)) }
            }
            waitForIdle()
            steps(restoration)
        }

    private fun inList(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) = inRoom { restoration ->
        tap(store.moment.roadmaps.first().title.orEmpty())
        tap("All roadmaps…")
        steps(restoration)
    }

    @Test
    fun `folders stand by name over the roadmaps in none, and one opens on all that are in it`() = inList {
        assertEquals(listOf("Health, 0 roadmaps", "Work, 2 roadmaps", "Loose roadmap | 0 of 1 done"), rows())
        val opens = onNode(folder("Work, 2 roadmaps")).fetchSemanticsNode().config[SemanticsActions.OnClick].label
        assertEquals("Open", opens)

        openFolder("Work, 2 roadmaps")
        onNodeWithText("Work").assertIsDisplayed()
        assertEquals(listOf("Big roadmap | 0 of 1 done", "Still syncing"), rows())

        goBack()
        openFolder("Health, 0 roadmaps")
        onNodeWithText("No roadmaps here yet").assertIsDisplayed()
        onNodeWithText("Make one with +, or move one here from All roadmaps.").assertIsDisplayed()

        goBack()
        openFolder("Work, 2 roadmaps")
        tap("Big roadmap")
        onNodeWithText("First task").assertIsDisplayed()
        assertEquals(listOf("big"), store.remembered)
    }

    @Test
    fun `of 200 roadmaps in a folder only those on the screen are drawn`() {
        val filed = List(200) { FakeRoadmap("$it", "Roadmap $it", listOf(FakeStep("step", "Task")), folder = "work") }
        store = RoadmapFake(roadmaps.take(1) + filed, folders = folders)

        inList {
            openFolder("Work, 200 roadmaps")
            val drawn = rows()
            assertEquals(List(drawn.size) { "Roadmap $it | 0 of 1 done" }, drawn)
            assertEquals(true, drawn.size in 5..15)
        }
    }

    @Test
    fun `whoever looks for a roadmap finds it in every folder, and reads which one it is in`() {
        val many = List(7) { FakeRoadmap("$it", "Small roadmap $it", listOf(FakeStep("step", "Task"))) }
        store = RoadmapFake(many + roadmaps, folders = folders)

        inList {
            type("ig road", "Find a roadmap")
            assertEquals(listOf("Big roadmap | Work · 0 of 1 done"), rows())

            onNode(hasSetTextAction()).performTextReplacement("loose")
            waitForIdle()
            assertEquals(listOf("Loose roadmap | 0 of 1 done"), rows())

            tapSymbol("Close")
            val small = List(7) { "Small roadmap $it | 0 of 1 done" }
            assertEquals(listOf("Health, 0 roadmaps", "Work, 2 roadmaps") + small + "Loose roadmap | 0 of 1 done", rows())
        }
    }

    @Test
    fun `the first folder is made from the bar, under a name that is not blank, and what was typed outlives the app`() {
        store = RoadmapFake(listOf(roadmaps.first()))

        inList { restoration ->
            tapSymbol("New folder")
            val create = hasText("Create") and hasClickAction()
            onNode(create).assertIsNotEnabled()
            type("  ", "Name")
            onNode(create).assertIsNotEnabled()
            onNode(hasSetTextAction()).performImeAction()
            assertEquals(emptyList<FakeFolder>(), store.moment.kept.folders)

            type(" Work ", "Name")
            restoration.emulateSaveAndRestore()
            onNode(create).assertIsEnabled()
            onNode(hasSetTextAction()).performImeAction()
            waitForIdle()
            onNode(hasSetTextAction()).assertDoesNotExist()
            assertEquals(listOf("Work, 0 roadmaps", "Loose roadmap | 0 of 1 done"), rows())
        }
    }

    @Test
    fun `a name that another folder has is said to be taken until another one is typed, and outlives the app`() = inList { restoration ->
        does(act = "Rename", folder("Health, 0 roadmaps"))
        type("work", "Name")
        tap("Rename")
        onNodeWithText("You already have a folder named Work.").assertIsDisplayed()

        restoration.emulateSaveAndRestore()
        onNodeWithText("You already have a folder named Work.").assertIsDisplayed()
        onNode(hasSetTextAction() and hasText("work")).assertIsDisplayed()

        type("Working out", "Name")
        onNodeWithText("You already have a folder named Work.").assertDoesNotExist()
        tap("Rename")
        assertEquals(listOf("Work, 2 roadmaps", "Working out, 0 roadmaps", "Loose roadmap | 0 of 1 done"), rows())
    }

    @Test
    fun `what was not saved leaves the name as it was typed`() = inList {
        openFolder("Work, 2 roadmaps")
        tapSymbol("Open the menu")
        tap("Rename")

        store.refusal = Refusal.FullOfFolders
        type("Office", "Name")
        tap("Rename")
        onNodeWithText("You can’t have more folders. Delete one to make room.").assertIsDisplayed()

        store.refusal = null
        store.writes = false
        tap("Rename")
        onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()

        store.writes = true
        tap("Rename")
        onNode(hasSetTextAction()).assertDoesNotExist()
        onNodeWithText("Office").assertIsDisplayed()
    }

    @Test
    fun `a roadmap is made in the folder whose page it was begun on, and in none once that is deleted`() = inList {
        openFolder("Health, 0 roadmaps")
        tap("New roadmap")
        onNode(hasSetTextAction()).performTextReplacement("Learn to sail")
        waitForIdle()
        tap("Create")

        // Its only step has the name too, and stands under the bar.
        onAllNodes(hasText("Learn to sail") and hasClickAction()).onFirst().performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
        tap("All roadmaps…")
        openFolder("Work, 2 roadmaps")
        tap("New roadmap")
        onNode(hasSetTextAction()).performTextReplacement("Bake bread")
        store.changeFolders { folders -> folders.filter { it.id != "work" } }
        waitForIdle()
        tap("Create")

        val filed = store.moment.roadmaps.associate { it.title to it.folder }
        assertEquals("health", filed["Learn to sail"])
        assertEquals(true, "Bake bread" in filed)
        assertEquals(null, filed["Bake bread"])
    }

    @Test
    fun `a folder that is deleted elsewhere takes its page with it, and whoever was typing its name is told`() = inList {
        val gone = hasText("The folder was deleted elsewhere.")
        openFolder("Health, 0 roadmaps")
        store.changeFolders { folders -> folders.filter { it.id != "health" } }
        waitForIdle()
        assertEquals(listOf("Work, 2 roadmaps", "Loose roadmap | 0 of 1 done"), rows())
        onNode(gone).assertDoesNotExist()

        openFolder("Work, 2 roadmaps")
        tapSymbol("Open the menu")
        tap("Rename")
        type("Office", "Name")
        store.changeFolders { emptyList() }
        waitForIdle()
        onNode(hasSetTextAction()).assertDoesNotExist()
        onNode(gone).assertIsDisplayed()
        assertEquals(3, rows().size)
    }

    // The phone may hear of it only as it writes.
    @Test
    fun `a name that comes too late for its folder is told to do so`() = inList {
        openFolder("Work, 2 roadmaps")
        tapSymbol("Open the menu")
        tap("Rename")
        type("Office", "Name")
        store.refusal = Refusal.FolderGone
        tap("Rename")

        onNode(hasSetTextAction()).assertDoesNotExist()
        onNodeWithText("The folder was deleted elsewhere.").assertIsDisplayed()
    }

    @Test
    fun `whoever has put the dialog away is told that the name was not saved`() = inList {
        does(act = "Rename", folder("Health, 0 roadmaps"))
        type("Garden", "Name")
        val answered = CompletableDeferred<Unit>()
        store.held = answered
        store.writes = false
        tap("Rename")
        tap("Cancel")

        answered.complete(Unit)
        waitForIdle()
        onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()
    }

    // The words pass after ten seconds, unless they are said again.
    @Test
    fun `whoever has sent the name of a folder that is gone meanwhile is told once`() = inList {
        openFolder("Work, 2 roadmaps")
        tapSymbol("Open the menu")
        tap("Rename")
        type("Office", "Name")

        val answered = CompletableDeferred<Unit>()
        store.held = answered
        store.refusal = Refusal.FolderGone
        tap("Rename")
        store.changeFolders { folders -> folders.filter { it.id != "work" } }
        waitForIdle()
        onNodeWithText("The folder was deleted elsewhere.").assertIsDisplayed()

        mainClock.advanceTimeBy(6_000)
        answered.complete(Unit)
        waitForIdle()
        mainClock.advanceTimeBy(6_000)
        waitForIdle()
        onNodeWithText("The folder was deleted elsewhere.").assertDoesNotExist()
    }

    @Test
    fun `what is open of a folder goes on with its new name, and with the twin that it became one with`() = inList {
        openFolder("Work, 2 roadmaps")
        store.changeFolders { folders -> folders.map { if (it.id == "work") it.copy(name = "Office") else it } }
        waitForIdle()
        onNodeWithText("Office").assertIsDisplayed()

        tapSymbol("Open the menu")
        tap("Rename")
        store.changeFolders { folders -> folders.filter { it.id != "work" } + FakeFolder("elder", "Office") }
        waitForIdle()
        type("Workshop", "Name")
        tap("Rename")
        onNodeWithText("Workshop").assertIsDisplayed()
        assertEquals(listOf(FakeFolder("health", "Health"), FakeFolder("elder", "Workshop")), store.moment.kept.folders)
    }

    @Test
    fun `a folder is deleted with the roadmaps that were asked about, and one that came since is in none`() = inList {
        store.openersElsewhere = 3
        tap("Loose roadmap")
        store.change { roadmaps -> roadmaps.map { if (it.id == "loose") it.copy(folder = "work") else it } }
        waitForIdle()
        tap("Loose roadmap")
        tap("All roadmaps…")
        openFolder("Work, 3 roadmaps")
        tapSymbol("Open the menu")
        tap("Delete folder")
        onNodeWithText("Delete Work?").assertIsDisplayed()
        val cost = "Keep its 3 roadmaps, or delete them too. That also removes 3 steps elsewhere that lead there. You can’t undo this."
        onNodeWithText(cost).assertIsDisplayed()

        val late = FakeRoadmap("late", "Late roadmap", listOf(FakeStep("step", "Task")), folder = "work")
        store.change { roadmaps -> roadmaps + late }
        waitForIdle()
        onNodeWithText(cost).assertIsDisplayed()
        tap("Delete 3 roadmaps too")
        assertEquals(listOf("Health, 0 roadmaps", "Late roadmap | 0 of 1 done"), rows())

        // The one that was open went too.
        goBack()
        onNodeWithText("Task").assertIsDisplayed()
    }

    @Test
    fun `a folder that is deleted alone leaves its roadmaps in none, and one that holds nothing goes at once`() = inList {
        does(act = "Delete folder", folder("Health, 0 roadmaps"))
        assertEquals(listOf("Work, 2 roadmaps", "Loose roadmap | 0 of 1 done"), rows())

        does(act = "Delete folder", folder("Work, 2 roadmaps"))
        tap("Cancel")
        assertEquals(listOf("Work, 2 roadmaps", "Loose roadmap | 0 of 1 done"), rows())

        does(act = "Delete folder", folder("Work, 2 roadmaps"))
        tap("Delete folder only")
        assertEquals(listOf("Loose roadmap | 0 of 1 done", "Big roadmap | 0 of 1 done", "Still syncing"), rows())
    }

    @Test
    fun `a guide that goes too is told, with roadmaps and without, and so is what was not deleted`() {
        val guided = folders.map { it.copy(guide = "Sleep first.") }
        store = RoadmapFake(roadmaps.take(2), folders = guided)

        inList {
            store.writes = false
            does(act = "Delete folder", folder("Health, 0 roadmaps"))
            onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()

            store.writes = true
            does(act = "Delete folder", folder("Health, 0 roadmaps"))
            onNodeWithText("Its guide goes with it. You can’t undo this.").assertIsDisplayed()
            onNodeWithText("Delete folder only").assertDoesNotExist()
            tap("Delete folder")
            assertEquals(listOf("Work, 1 roadmap", "Loose roadmap | 0 of 1 done"), rows())

            does(act = "Delete folder", folder("Work, 1 roadmap"))
            onNodeWithText("Its guide goes with it. Keep its 1 roadmap, or delete it too. You can’t undo this.").assertIsDisplayed()
        }
    }

    @Test
    fun `a question goes on with the twin of its folder, and closes once that is deleted elsewhere`() = inList {
        does(act = "Delete folder", folder("Work, 2 roadmaps"))
        store.changeFolders { folders -> folders.filter { it.id != "work" } + FakeFolder("elder", "Work") }
        waitForIdle()
        onNodeWithText("Delete Work?").assertIsDisplayed()
        tap("Delete folder only")
        assertEquals(listOf(FakeFolder("health", "Health")), store.moment.kept.folders)

        val guided = FakeFolder("health", "Health", guide = "Sleep first.")
        store.changeFolders { listOf(guided) }
        waitForIdle()
        does(act = "Delete folder", folder("Health, 0 roadmaps"))
        store.changeFolders { emptyList() }
        waitForIdle()
        onNodeWithText("Delete Health?").assertDoesNotExist()
        onNodeWithText("The folder was deleted elsewhere.").assertIsDisplayed()
    }

    @Test
    fun `with folders and no roadmap the empty room leads to them`() {
        store = RoadmapFake(emptyList(), folders = folders)

        inRoom {
            onNodeWithText("No roadmaps yet").assertIsDisplayed()
            tap("All roadmaps")
            assertEquals(listOf("Health, 0 roadmaps", "Work, 0 roadmaps"), rows())
        }

        store = RoadmapFake(emptyList())
        inRoom { onNode(hasText("All roadmaps")).assertDoesNotExist() }
    }
}
