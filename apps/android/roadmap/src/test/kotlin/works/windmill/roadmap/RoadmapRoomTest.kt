package works.windmill.roadmap

import android.content.ClipboardManager
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.waitFor
import works.windmill.roadmap.kept.AsideChange
import works.windmill.roadmap.kept.AsideDeed
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.AsideReason
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakePlan
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepState

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class RoadmapRoomTest {
    private val big = FakeRoadmap(
        "big",
        "Big roadmap",
        listOf(
            FakeStep("one", "First task"),
            FakeStep("two", "Second task", "Bring the ladder", hue = Hue.Olive),
            FakeStep("three", "Third task", after = setOf("one")),
            FakeStep("map", "Small tasks", opens = OpenedRoadmap("small", counts = Counts(0, 1))),
        ),
    )
    private val small = FakeRoadmap("small", "Small roadmap", listOf(FakeStep("only", "Only task")))
    private var store = RoadmapFake(listOf(big, small))
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }
    private var isRead by mutableStateOf(true)
    private var seat by mutableStateOf(SharingSeat())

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
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, sharing = seat).takeIf { isRead }) }
            }
            waitForIdle()
            steps(restoration)
        }

    // The names of the rows, and the heads between them, from the top down.
    private fun AndroidComposeUiTest<ComponentActivity>.list(): List<String> {
        val isListed = SemanticsMatcher("is a row or a head") {
            it.config.contains(SemanticsActions.OnLongClick) || it.config.contains(SemanticsProperties.Heading)
        }
        return onAllNodes(isListed and !hasContentDescription("New step") and !hasSetTextAction())
            .fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .drop(1)
            .map { it.config[SemanticsProperties.Text].first().text }
    }

    @Test
    fun `a ring ticks a step off where it stands, and then the step goes and what it unlocked comes up`() = inRoom {
        assertEquals(listOf("Up next", "First task", "Second task", "Small tasks", "Locked", "Third task"), list())

        onNode(hasText("First task") and hasClickAction()).performTouchInput { click(Offset(28f, centerY)) }
        waitForIdle()
        onNodeWithText("1 of 4 done").assertIsDisplayed()
        onNode(hasText("First task") and hasClickAction()).assert(hasStateDescription("Done. Use the Reset action to take it back."))
        assertEquals(listOf("Up next", "First task", "Second task", "Small tasks", "Locked", "Third task"), list())

        wait(seconds = 3)
        assertEquals(listOf("Up next", "Second task", "Third task", "Small tasks", "Done"), list() + "Done")
    }

    @Test
    fun `the line under the name tells that the phone is offline, on the Board and on the Graph`() = inRoom {
        onNodeWithText("0 of 4 done").assertIsDisplayed()

        seat = SharingSeat(isOffline = true)
        waitForIdle()
        onNodeWithText("0 of 4 done · Offline").assertIsDisplayed()
        tapSymbol("Show Graph")
        onNodeWithText("0 of 4 done · Offline").assertIsDisplayed()

        seat = SharingSeat()
        waitForIdle()
        onNodeWithText("0 of 4 done").assertIsDisplayed()
    }

    @Test
    fun `swipes tick off, open a roadmap and ask before they delete`() = inRoom {
        onNode(hasText("Second task") and hasClickAction()).performTouchInput { swipeRight() }
        wait(seconds = 3)
        assertEquals(listOf("two"), store.steps("big").filter { it.doneAt != null }.map { it.id })

        onNode(hasText("First task") and hasClickAction()).performTouchInput { swipeLeft() }
        waitForIdle()
        onNodeWithText("Delete First task?").assertIsDisplayed()
        tap("Delete step")
        assertEquals(listOf("two", "three", "map"), store.steps("big").map { it.id })

        onNode(hasText("Small tasks") and hasClickAction()).performTouchInput { swipeRight() }
        waitForIdle()
        onNodeWithText("Small roadmap").assertIsDisplayed()
        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
    }

    @Test
    fun `a step begun from a row comes after it, and is brought into sight`() {
        val waiting = List(30) { FakeStep("later $it", "Later task $it", after = setOf("one")) }
        store = RoadmapFake(listOf(big.copy(steps = big.steps + waiting)))

        inRoom {
            does("Add next step", "First task")
            onNodeWithText("Lands in Locked · Needs First task").assertIsDisplayed()
            type("New task", "Name this step")
            tap("Create")

            assertEquals(setOf("one"), store.steps("big").last().after)
            onNodeWithText("New task").assertIsDisplayed()
            assertEquals(setOf("step 1"), work.lit)
        }
    }

    @Test
    fun `what is typed is there again after Android has ended the app, and is made once`() = inRoom { restoration ->
        tapSymbol("New step")
        type("New task", "Name this step")
        type("With a description", "Description")
        restoration.emulateSaveAndRestore()
        waitForIdle()
        tap("Create")

        val made = store.steps("big").last()
        assertEquals(listOf("step 1", "New task", "With a description"), listOf(made.id, made.title, made.description))
        assertEquals(5, store.steps("big").size)
    }

    // Each time the app is closed with the form open, and nothing is left of it but what the phone keeps.
    @Test
    fun `a step that was left half made comes back as it was left with the next New step, until its form is closed`() {
        inRoom {
            tapSymbol("New step")
            type("New task", "Name this step")
            tap("Lands in Up next")
            tap("Requires")
            tap("First task")
            mainClock.advanceTimeBy(1_000)
        }

        inRoom {
            tapSymbol("New step")
            onNodeWithText("New task").assertIsDisplayed()
            tap("Lands in Locked · Needs First task")
            tap("Links")
            tap("New link")
            type("https://exam", "New link")
            runOnUiThread { (activity!!.lifecycle as LifecycleRegistry).currentState = Lifecycle.State.CREATED }
            waitForIdle()
        }

        inRoom {
            tapSymbol("New step")
            onNodeWithText("https://exam").assertIsDisplayed()
            goBack()
            goBack()
            closeSheet()

            tapSymbol("New step")
            onNodeWithText("Name this step").assertIsDisplayed()
            onNodeWithText("Lands in Up next").assertIsDisplayed()
        }
        assertEquals(4, store.steps("big").size)
    }

    @Test
    fun `a new step is given its places before it is made, and keeps them after Android has ended the app`() = inRoom { restoration ->
        tapSymbol("New step")
        type("New task", "Name this step")
        onNodeWithText("Requires").assertDoesNotExist()

        tap("Lands in Up next")
        tap("Kind")
        tap("Milestone")
        tap("Requires")
        tap("First task")
        restoration.emulateSaveAndRestore()
        waitForIdle()
        onNodeWithText("Second task").assertIsDisplayed()
        goBack()
        onNodeWithText("Lands in Locked · Needs First task").assertIsDisplayed()

        tap("Opens")
        onNodeWithText("1 comes before this").assertIsDisplayed()
        tap("Second task")
        tap("Third task")
        tap("Second task")
        goBack()
        tap("Roadmap")
        tap("Small roadmap")
        assertEquals(4, store.steps("big").size)
        onNodeWithText("New task").assertIsDisplayed()
        tap("Create")

        val made = store.steps("big").last()
        assertEquals(listOf("New task", Hue.Gold, setOf("one"), "small"), listOf(made.title, made.hue, made.after, made.opens?.id))
        assertEquals(setOf("one", made.id), store.steps("big").single { it.id == "three" }.after)
        assertEquals(emptySet<String>(), store.steps("big").single { it.id == "two" }.after)
    }

    @Test
    fun `the sheet of a new step comes back up where one of its places is left at once`() = inRoom {
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Lands in Up next")
        val place = { onNodeWithText("New task").fetchSemanticsNode().boundsInRoot }
        val stands = place()

        mainClock.autoAdvance = false
        onNodeWithText("Requires").performClick()
        mainClock.advanceTimeUntil { place() != stands }
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        mainClock.autoAdvance = true
        waitForIdle()
        assertEquals(stands, place())
    }

    @Test
    fun `links are added to a new step, renamed and deleted before it is made`() = inRoom {
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Lands in Up next")
        tap("Links")
        for (name in listOf("Shop", "Map")) {
            tap("New link")
            type("https://example.com/$name", "New link")
            tapSymbol("Save")
        }
        onAllNodes(hasText("example.com") and hasClickAction()).onLast().performCustomAccessibilityActionWithLabel("Delete")
        waitForIdle()
        does("Rename", "example.com")
        type("Store", "Title")
        tapSymbol("Save")

        goBack()
        tap("Create")
        assertEquals(listOf("Store" to "https://example.com/Shop"), store.steps("big").last().links.map { it.title to it.url })
    }

    @Test
    fun `a new step goes without a word until a link was typed for it, and then asks`() = inRoom {
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Lands in Up next")
        tap("Kind")
        tap("Milestone")
        closeSheet()
        onNodeWithText("Discard step?").assertDoesNotExist()
        onNodeWithText("New task").assertDoesNotExist()

        tapSymbol("New step")
        tap("Lands in Up next")
        tap("Links")
        tap("New link")
        type("https://example.com/shop", "New link")
        tapSymbol("Save")
        goBack()
        closeSheet()
        onNodeWithText("Discard step?").assertIsDisplayed()
        tap("Cancel")
        onNode(hasText("Links") and hasText("1")).assertIsDisplayed()

        closeSheet()
        tap("Discard step")
        onNodeWithText("Links").assertDoesNotExist()
        assertEquals(4, store.steps("big").size)
    }

    @Test
    fun `the kinds are edited from a new step, which is there again afterwards`() = inRoom {
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Lands in Up next")
        tap("Kind")
        tap("Edit kinds…")
        onNodeWithText("New task").assertDoesNotExist()

        goBack()
        onNodeWithText("New task").assertIsDisplayed()
        onNodeWithText("Requires").assertIsDisplayed()
        tap("Lands in Up next")
        onNodeWithText("Requires").assertDoesNotExist()

        tap("Lands in Up next")
        onNodeWithText("Requires").assertExists()
        type("Big task", "Name this step")
        onNodeWithText("Requires").assertDoesNotExist()
    }

    @Test
    fun `a refusal is told in the sheet that asked, and the words stay`() = inRoom {
        store.refusal = Refusal.ChangedElsewhere
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Create")

        onNodeWithText("This roadmap changed elsewhere.").assertIsDisplayed()
        onNodeWithText("New task").assertIsDisplayed()
    }

    @Test
    fun `a search finds names and descriptions, holds after the app was ended, and Back ends it`() = inRoom { restoration ->
        tap("Big roadmap")
        tap("Find a step")
        type("ladder", "Find a step")
        assertEquals(listOf("Up next", "Second task"), list())

        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertEquals(listOf("Up next", "Second task"), list())

        goBack()
        assertEquals(listOf("Up next", "First task", "Second task", "Small tasks", "Locked", "Third task"), list())
    }

    @Test
    fun `a search by a kind that no step has any more says that none match`() = inRoom {
        tap("Big roadmap")
        tap("Find a step")
        tap("Learn")
        assertEquals(listOf("Up next", "Second task"), list())

        store.change("big") { steps -> steps.map { it.copy(hue = Hue.Terracotta) } }
        waitForIdle()
        onNodeWithText("No steps match").assertIsDisplayed()

        type("Paint", "Find a step")
        onNodeWithText("No steps match “Paint”").assertIsDisplayed()
    }

    @Test
    fun `a new step whose name does not match ends the search that would hide it`() = inRoom {
        tap("Big roadmap")
        tap("Find a step")
        type("Paint", "Find a step")
        tap("New step “Paint”")
        type("Varnish", "Name this step")
        tap("Create")

        assertEquals(listOf("Up next", "First task", "Second task", "Small tasks", "Varnish", "Locked", "Third task"), list())
    }

    @Test
    fun `several steps are chosen, recolored and deleted, and Back lets them go`() = inRoom {
        does("Select", "First task")
        tap("Third task")
        onNodeWithText("2 selected").assertIsDisplayed()
        tap("Recolor")
        tap("Plum")
        assertEquals(listOf(Hue.Plum, Hue.Olive, Hue.Plum, Hue.Terracotta), store.steps("big").map { it.hue })

        does("Select", "First task")
        tap("Select all")
        tap("Second task")
        tap("Delete 3 steps")
        onNodeWithText("Delete 3 steps?").assertIsDisplayed()
        onAllNodes(hasText("Delete 3 steps") and hasClickAction())[1].performClick()
        waitForIdle()
        assertEquals(listOf("two"), store.steps("big").map { it.id })

        does("Select", "Second task")
        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
    }

    @Test
    fun `the last starting step stays, and the foot says why`() = inRoom {
        store.refusal = Refusal.KeepsOneStart
        does("Delete step", "First task")

        onNodeWithText("A roadmap keeps one starting step").assertIsDisplayed()
        assertEquals(4, store.steps("big").size)
    }

    @Test
    fun `the list is read once it is looked at, and tells what was done meanwhile`() = inRoom {
        onNode(hasText("First task") and hasClickAction()).performTouchInput { click(Offset(28f, centerY)) }
        wait(seconds = 3)
        onNodeWithText("1 of 4 done").assertIsDisplayed()
        assertEquals(0, store.listings)

        tap("Big roadmap")
        assertEquals(1, store.listings)
        tap("All roadmaps…")
        onNode(hasText("Big roadmap") and hasText("1 of 4 done", substring = true)).assertIsDisplayed()

        store.change { roadmaps -> roadmaps.map { it.copy(title = "Renamed ${it.id}") } }
        waitForIdle()
        onNodeWithText("Renamed small").assertIsDisplayed()
        assertEquals(2, store.listings)
    }

    @Test
    fun `another roadmap is opened from the list, and the one that is deleted gives way`() = inRoom {
        tap("Big roadmap")
        tap("All roadmaps…")
        tap("Small roadmap")
        assertEquals(listOf("small"), store.remembered)
        onNodeWithText("Only task").assertIsDisplayed()

        tap("Small roadmap")
        tap("All roadmaps…")
        does("Delete roadmap", "Small roadmap")
        tap("Delete roadmap")
        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
        assertEquals(listOf("big"), store.moment.roadmaps.map { it.id })
    }

    @Test
    fun `a long list is searched, and its cross brings every roadmap back`() {
        store = RoadmapFake(List(9) { FakeRoadmap("$it", "Roadmap $it", listOf(FakeStep("step", "Big task"))) })

        inRoom {
            tap("Roadmap 0")
            tap("All roadmaps…")
            type("roadmap 7", "Find a roadmap")
            assertEquals(listOf("Roadmap 7"), list())

            tapSymbol("Close")
            assertEquals(List(9) { "Roadmap $it" }, list())
            onNodeWithContentDescription("New roadmap").assertIsDisplayed()
        }
    }

    @Test
    fun `a roadmap begins with a copied plan, which names it, or with its name alone`() {
        store = RoadmapFake(emptyList())
        store.plans["# Learn to sail"] = FakePlan("Learn to sail", listOf(PlannedStep("Tie a knot", Hue.Olive, StepState.UpNext)))

        inRoom {
            tap("New roadmap")
            copy("nothing of a plan")
            tap("A copied plan")
            waitFor(hasText("No text to paste"))

            copy("# Learn to sail")
            tap("A copied plan")
            waitFor(hasText("Tie a knot"))
            onNode(hasSetTextAction()).performTextClearance()
            waitForIdle()
            tap("Create")
            assertEquals(listOf("Learn to sail"), store.moment.roadmaps.map { it.title })
            assertEquals(listOf("Up next", "Tie a knot"), list())

            tap("Learn to sail")
            tap("All roadmaps…")
            tap("New roadmap")
            onNode(hasSetTextAction()).performTextInput("Bake bread")
            waitForIdle()
            tap("Create")
            assertEquals(listOf("Up next", "Bake bread"), list())
        }
    }

    @Test
    fun `a new roadmap that holds a name or a plan asks before it goes, and an empty one does not`() {
        store = RoadmapFake(emptyList())
        store.plans["# Learn to sail"] = FakePlan(null, listOf(PlannedStep("Tie a knot", Hue.Olive, StepState.UpNext)))

        inRoom { restoration ->
            tap("New roadmap")
            tapSymbol("Close")
            onNodeWithText("No roadmaps yet").assertIsDisplayed()

            tap("New roadmap")
            type("Bake bread", "Name your roadmap")
            goBack()
            restoration.emulateSaveAndRestore()
            waitForIdle()
            onNodeWithText("Discard draft?").assertIsDisplayed()
            tap("Keep editing")
            onNodeWithText("Bake bread").assertIsDisplayed()
            tapSymbol("Close")
            tap("Discard")
            onNodeWithText("No roadmaps yet").assertIsDisplayed()

            tap("New roadmap")
            copy("# Learn to sail")
            tap("A copied plan")
            waitFor(hasText("Tie a knot"))
            onNode(hasText("Create")).assertIsNotEnabled()
            tapSymbol("Close")
            tap("Discard")
            onNodeWithText("No roadmaps yet").assertIsDisplayed()
            assertEquals(emptyList<String>(), store.moment.roadmaps.map { it.title })
        }
    }

    @Test
    fun `copied steps are read back before they are added`() {
        store.plans["- Buy paint"] = FakePlan(null, listOf(PlannedStep("Buy paint", Hue.Gold, StepState.UpNext)))

        inRoom {
            copy("- Buy paint")
            onNodeWithContentDescription("New step").performTouchInput { longClick() }
            waitForIdle()
            tap("Paste steps")
            waitFor(hasText("Buy paint"))
            assertEquals(4, store.steps("big").size)

            tap("Add")
            assertEquals("Buy paint", store.steps("big").last().title)
            assertEquals(listOf("Up next", "First task", "Second task", "Small tasks", "Buy paint", "Locked", "Third task"), list())
        }
    }

    @Test
    fun `what a person had open outlives the time in which there is nothing to show`() = inRoom {
        tap("Big roadmap")
        tap("Find a step")
        type("ladder", "Find a step")
        isRead = false
        waitForIdle()
        isRead = true
        waitForIdle()

        assertEquals(listOf("Up next", "Second task"), list())
    }

    @Test
    fun `a roadmap deleted on another device closes, and the one it was opened from is seen`() {
        val other = FakeRoadmap("other", "Other roadmap", listOf(FakeStep("one", "Other task")))
        store = RoadmapFake(listOf(other, big, small))

        inRoom {
            tap("Other roadmap")
            tap("Big roadmap")
            does("Open roadmap", "Small tasks")
            onNodeWithText("Only task").assertIsDisplayed()
            tapSymbol("Show Graph")
            assertEquals(setOf("small"), store.onGraph)

            store.change { roadmaps -> roadmaps.filter { it.id != "small" } }
            waitForIdle()
            onNodeWithText("Big roadmap").assertIsDisplayed()
            assertEquals(emptySet<String>(), store.onGraph)
        }
    }

    @Test
    fun `what was typed of a new step is set aside as its roadmap is deleted on another device`() = inRoom {
        does("Open roadmap", "Small tasks")
        tapSymbol("New step")
        type("New task", "Name this step")
        store.change { roadmaps -> roadmaps.filter { it.id != "small" } }
        waitForIdle()
        onNodeWithText("Create").assertDoesNotExist()

        tap("Big roadmap")
        tap("1 set aside")
        for (words in listOf("Small roadmap", "New task", "New step", "The roadmap was deleted elsewhere.")) {
            onNodeWithText(words).assertIsDisplayed()
        }
    }

    @Test
    fun `a link that is still being typed for a new step is set aside with it, and what was let go is not`() = inRoom {
        does("Open roadmap", "Small tasks")
        tapSymbol("New step")
        type("New task", "Name this step")
        tap("Lands in Up next")
        tap("Links")
        tap("New link")
        type("https://example.com/shop", "New link")
        tapSymbol("Save")

        does("Rename", "example.com")
        type("Store", "Title")
        goBack()
        tap("New link")
        type("https://exam", "New link")
        store.change { roadmaps -> roadmaps.filter { it.id != "small" } }
        waitForIdle()

        tap("Big roadmap")
        tap("1 set aside")
        tapSymbol("More")
        tap("Copy")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("New task\n\nhttps://example.com/shop\n\nhttps://exam", clipboard.primaryClip?.getItemAt(0)?.text.toString())
    }

    @Test
    fun `roadmaps that led to the open one are deleted on another device, which closes nothing, and Back leads past them`() {
        val toBig = FakeStep("way", "Big tasks", opens = OpenedRoadmap("big", counts = Counts(0, 4)))
        val home = FakeRoadmap("home", "Home roadmap", listOf(toBig))
        val toHome = FakeStep("way", "Home tasks", opens = OpenedRoadmap("home", counts = Counts(0, 1)))
        val old = FakeRoadmap("old", "Old roadmap", listOf(toHome))
        val other = FakeRoadmap("other", "Other roadmap", listOf(FakeStep("one", "Other task")))
        store = RoadmapFake(listOf(old, other, home, big, small))

        inRoom {
            does("Open roadmap", "Home tasks")
            does("Open roadmap", "Big tasks")
            does("Open roadmap", "Small tasks")
            tapSymbol("New step")
            type("New task", "Name this step")
            store.change { roadmaps -> roadmaps.filter { it.id !in setOf("old", "big") } }
            waitForIdle()

            tap("Create")
            assertEquals(listOf("Up next", "Only task", "New task"), list())

            tapSymbol("Back")
            onNodeWithText("Home roadmap").assertIsDisplayed()
            onNodeWithContentDescription("Back").assertDoesNotExist()
        }
    }

    // The dialog was open while more came to one of its changes. What the person was asked about goes, and the rest stays.
    @Test
    fun `what was set aside is copied whole or discarded, after a question about what was on the screen`() {
        val renamed = AsideChange("1", "Big task", AsideDeed.StepEdited, "Big task\n\nBring the ladder")
        val noted = AsideChange("2", "Small task", AsideDeed.NoteEdited, "Two at a time.")
        val more = noted.copy(words = "Two at a time.\n\nOr three.")
        val lost = { changes: List<AsideChange> -> listOf(AsideGroup("Lost roadmap", AsideReason.RoadmapDeleted, changes)) }
        store = RoadmapFake(listOf(big, small), setAside = lost(listOf(renamed, noted)))

        inRoom { restoration ->
            tap("Big roadmap")
            tap("2 set aside")
            restoration.emulateSaveAndRestore()
            waitForIdle()
            onNodeWithText("Lost roadmap").assertIsDisplayed()
            onNodeWithText("The roadmap was deleted elsewhere.").assertIsDisplayed()

            onAllNodes(hasContentDescription("More"))[0].performClick()
            tap("Copy")
            val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
            assertEquals("Big task\n\nBring the ladder", clipboard.primaryClip?.getItemAt(0)?.text.toString())

            onAllNodes(hasContentDescription("More"))[1].performClick()
            tap("Discard")
            tap("Cancel")
            assertEquals(emptyList<AsideChange>(), store.discarded)
            tap("Discard all")
            onNodeWithText("Discard 2 changes?").assertIsDisplayed()
            onNodeWithText("They’re removed from this phone.").assertIsDisplayed()
            tap("Cancel")

            onAllNodes(hasContentDescription("More"))[0].performClick()
            tap("Discard")
            onNodeWithText("Discard 1 change?").assertIsDisplayed()
            onNodeWithText("It’s removed from this phone.").assertIsDisplayed()
            tap("Discard")
            assertEquals(listOf(renamed), store.discarded)

            tap("Discard all")
            store.setAside(lost(listOf(more)))
            waitForIdle()
            tap("Discard")
            assertEquals(listOf(renamed, noted), store.discarded)
            onNodeWithText("Small task").assertIsDisplayed()

            tap("Discard all")
            tap("Discard")
            assertEquals(listOf(renamed, noted, more), store.discarded)
            onNodeWithText("Up next").assertIsDisplayed()
        }
    }

    @Test
    fun `every reason and every kind of change that is set aside has its words`() {
        val reasons = mapOf(
            AsideReason.RoadmapDeleted to "The roadmap was deleted elsewhere.",
            AsideReason.RoadmapFull to "The roadmap reached its limit.",
            AsideReason.AccessEnded to "Editing access ended.",
            AsideReason.NoteTooLong to "The combined note is too long.",
            AsideReason.StepDeleted to "The step was deleted elsewhere.",
        )
        val deeds = mapOf(
            AsideDeed.NewStep to "New step",
            AsideDeed.StepEdited to "Step edited",
            AsideDeed.NewKind to "New kind",
            AsideDeed.KindEdited to "Kind edited",
            AsideDeed.RoadmapRenamed to "Roadmap renamed",
            AsideDeed.GuideEdited to "Guide edited",
            AsideDeed.NewSubtask to "New subtask",
            AsideDeed.SubtaskEdited to "Subtask edited",
            AsideDeed.NewLink to "New link",
            AsideDeed.LinkEdited to "Link edited",
            AsideDeed.NoteEdited to "Note edited",
        )
        assertEquals(AsideReason.entries.toSet() to AsideDeed.entries.toSet(), reasons.keys to deeds.keys)
        val change = AsideChange("1", "Big task", AsideDeed.StepEdited, "Big task")
        store = RoadmapFake(emptyList(), setAside = listOf(AsideGroup("Lost roadmap", AsideReason.RoadmapDeleted, listOf(change))))

        inRoom {
            tap("1 set aside")

            for ((reason, words) in reasons) {
                store.setAside(listOf(AsideGroup("Lost roadmap", reason, listOf(change))))
                waitForIdle()
                onNodeWithText(words).assertIsDisplayed()
            }
            for ((deed, words) in deeds) {
                store.setAside(listOf(AsideGroup("Lost roadmap", AsideReason.RoadmapDeleted, listOf(change.copy(deed = deed)))))
                waitForIdle()
                onNodeWithText(words).assertIsDisplayed()
            }
        }
    }

    @Test
    fun `what was set aside is reached where no roadmap is left, and the page closes once it is discarded`() {
        val change = AsideChange("1", "Big task", AsideDeed.StepEdited, "Big task")
        store = RoadmapFake(emptyList(), setAside = listOf(AsideGroup("Lost roadmap", AsideReason.RoadmapDeleted, listOf(change))))

        inRoom {
            tap("1 set aside")
            onNodeWithText("Lost roadmap").assertIsDisplayed()
            goBack()
            tap("1 set aside")
            tap("Discard all")
            tap("Discard")

            onNodeWithText("No roadmaps yet").assertIsDisplayed()
            onNodeWithText("New roadmap").assertIsDisplayed()
            onNodeWithText("set aside", substring = true).assertDoesNotExist()
        }
    }

    @Test
    fun `a Board of 5,000 steps is read in windows, and each of them once on the way down`() {
        store = RoadmapFake(listOf(FakeRoadmap("large", "Large roadmap", List(5_000) { FakeStep("$it", "Task $it") })))

        inRoom {
            assertTrue("${store.windows} windows at first", store.windows <= 6)

            val list = onNode(hasScrollToIndexAction())
            for (at in 0..5_000 step 10) list.performScrollToIndex(at)
            waitForIdle()

            onNodeWithText("Task 4999").assertIsDisplayed()
            assertEquals(100, store.windows)
        }
    }

    // What the page says, beside its bar, and whether it turns, once a ring that comes late has come.
    private fun AndroidComposeUiTest<ComponentActivity>.told(): Pair<List<String>, Boolean> {
        waitForIdle()
        mainClock.advanceTimeBy(1_000)
        waitForIdle()
        val words = listOf("Needs a connection", "This roadmap isn’t on this phone.", "Couldn’t load this roadmap", "No roadmaps yet")
        val turns = onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.ProgressBarRangeInfo)).fetchSemanticsNodes().isNotEmpty()

        return words.filter { onAllNodes(hasText(it)).fetchSemanticsNodes().isNotEmpty() } to turns
    }

    @Test
    fun `a roadmap on its way turns only while it can come, and says so where it cannot`() {
        store = RoadmapFake(listOf(FakeRoadmap("coming", null, emptyList(), awaits = Awaits.Answers), small))
        inRoom {
            val offline = listOf("Needs a connection", "This roadmap isn’t on this phone.")
            val expected = mapOf(
                Awaits.Answers to (emptyList<String>() to true),
                Awaits.Network to (offline to false),
                // Their words come with the way to sign in.
                Awaits.SignIn to (emptyList<String>() to false),
                Awaits.Update to (emptyList<String>() to false),
            )

            val shown = Awaits.entries.associateWith { awaits ->
                store.change { roadmaps -> roadmaps.map { if (it.id == "coming") it.copy(awaits = awaits) else it } }
                told()
            }
            assertEquals(expected, shown)

            // It closes no way to the others, and goes by no name that it does not have.
            tap("Still syncing")
            tap("Small roadmap")
            onNodeWithText("Only task").assertIsDisplayed()
        }
    }

    @Test
    fun `a roadmap on its way is called by its name as soon as that is here`() {
        val coming = FakeRoadmap("coming", null, emptyList(), awaits = Awaits.Answers)
        store = RoadmapFake(listOf(coming, small))
        inRoom {
            onNodeWithText("Still syncing").assertIsDisplayed()

            store.change { listOf(coming.copy(title = "Late roadmap"), small) }
            waitForIdle()
            onNodeWithText("Late roadmap").assertIsDisplayed()
        }
    }

    @Test
    fun `no roadmap is said to be missing from a search before all of them are here`() {
        val here = List(9) { FakeRoadmap("$it", "Roadmap $it", listOf(FakeStep("step", "Big task"))) }
        store = RoadmapFake(here + FakeRoadmap("coming", null, emptyList(), awaits = Awaits.Answers), awaits = Awaits.Answers)
        inRoom {
            tap("Roadmap 0")
            tap("All roadmaps…")
            type("garden", "Find a roadmap")
            onNodeWithText("Still syncing").assertIsDisplayed()
            onNodeWithText("No roadmaps match “garden”").assertDoesNotExist()

            // All are listed, and the words may be the title of the one that has none yet.
            store.wait(null)
            waitForIdle()
            onNodeWithText("Still syncing").assertIsDisplayed()

            store.change { here }
            waitForIdle()
            onNodeWithText("No roadmaps match “garden”").assertIsDisplayed()
        }
    }

    @Test
    fun `a room with nothing in it is called empty only once all of it is here`() {
        store = RoadmapFake(emptyList(), awaits = Awaits.Answers)
        inRoom {
            assertEquals(emptyList<String>() to true, told())
            onNodeWithText("Still syncing").assertIsDisplayed()

            store.wait(Awaits.Network)
            assertEquals(listOf("Needs a connection") to false, told())

            store.wait(null)
            assertEquals(listOf("No roadmaps yet") to false, told())
        }
    }
}
