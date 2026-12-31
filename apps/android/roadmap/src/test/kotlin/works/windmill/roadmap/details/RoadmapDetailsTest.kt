@file:OptIn(ExperimentalTestApi::class, ExperimentalCoroutinesApi::class)

package works.windmill.roadmap.details

import android.app.Activity
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.runAndroidComposeUiTest
import androidx.compose.ui.test.swipeLeft
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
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
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.does
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.FakeFolder
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.GuideAbove
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.type
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
class RoadmapDetailsTest {
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap(
                "big",
                "Big roadmap",
                listOf(FakeStep("one", "First task"), FakeStep("two", "Second task", hue = Hue.Sky)),
                about = RoadmapAbout(
                    guide = "A step a day.",
                    kinds = listOf(
                        LegendKind("build", Kind(Hue.Terracotta, "Build"), "Things you make", steps = 1),
                        LegendKind(null, Kind(Hue.Sky, null), steps = 1),
                        LegendKind("rest", Kind(Hue.Plum, "Rest"), isRemovable = true),
                    ),
                    nextHue = Hue.Olive,
                ),
            ),
        ),
    )
    private val about get() = store.moment.roadmaps.single().about
    private val title get() = store.moment.roadmaps.single().title
    private var work by mutableStateOf(newWork())
    private var seat by mutableStateOf(SharingSeat())

    private fun newWork() = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inDetails(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val clock = Clock.fixed(Instant.parse("2030-01-31T12:00:00Z"), ZoneOffset.UTC)
            val restoration = StateRestorationTester(this)
            restoration.setContent { WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, clock = clock, sharing = seat)) } }
            waitForIdle()
            tap("Big roadmap")
            tap("Roadmap details")
            steps(restoration)
        }

    // What the menu that is open offers, from the top down.
    private fun AndroidComposeUiTest<ComponentActivity>.choices(): List<String> =
        onAllNodes(hasAnyAncestor(isPopup()) and hasClickAction()).fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .mapNotNull { row -> row.config.getOrNull(SemanticsProperties.Text)?.joinToString { it.text } }

    private fun say(change: (RoadmapAbout) -> RoadmapAbout) =
        store.change { roadmaps -> roadmaps.map { it.copy(about = change(it.about)) } }

    // The heads and the rows of the page of what happened, from the top down, as TalkBack says them.
    private fun AndroidComposeUiTest<ComponentActivity>.told(): List<String> =
        onAllNodes(hasAnyAncestor(hasScrollToIndexAction()) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Text)).fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .map { row ->
                val symbol = row.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
                (symbol + row.config[SemanticsProperties.Text].map { it.text }).joinToString(", ")
            }

    @Test
    fun `the activity tells of each step by the day, and a row leads to its step and past the details on the way back`() = inDetails {
        store.change("big") {
            listOf(
                FakeStep("one", "First task", addedAt = Instant.parse("2029-12-01T08:00:00Z"), doneAt = Instant.parse("2030-01-31T09:12:00Z")),
                FakeStep("two", null, addedAt = Instant.parse("2030-01-02T08:00:00Z"), doneAt = Instant.parse("2030-01-30T18:20:00Z")),
            )
        }
        waitForIdle()

        tap("Activity")
        assertEquals(
            listOf(
                "Today",
                "Completed, First task, 9:12 AM",
                "Yesterday",
                "Completed, Untitled step, 6:20 PM",
                "Earlier",
                "Added, Untitled step, Jan 2",
                "Added, First task, Dec 1, 2029",
            ),
            told(),
        )

        onAllNodesWithText("Untitled step").onLast().performClick()
        waitForIdle()
        onNodeWithContentDescription("Open the menu").assertIsDisplayed()
        goBack()
        onNodeWithText("2 of 2 done").assertIsDisplayed()
    }

    @Test
    fun `steps added together share a row, which stays unfolded as one more comes to them`() = inDetails { restoration ->
        val together = List(4) { FakeStep("$it", "Task $it", addedAt = Instant.parse("2030-01-31T08:02:00Z")) }
        store.change("big") { together }
        waitForIdle()

        tap("Activity")
        assertEquals(listOf("Today", "Added, 4 steps, 8:02 AM"), told())
        tap("4 steps")
        val unfolded = listOf(
            "Today",
            "Added, 4 steps, 8:02 AM",
            "Added, Task 3, 8:02 AM",
            "Added, Task 2, 8:02 AM",
            "Added, Task 1, 8:02 AM",
            "Added, Task 0, 8:02 AM",
        )
        assertEquals(unfolded, told())

        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertEquals(unfolded, told())

        store.change("big") { it + FakeStep("4", "Task 4", addedAt = Instant.parse("2030-01-31T08:02:00Z")) }
        waitForIdle()
        assertEquals("Added, 5 steps, 8:02 AM", told()[1])
        assertEquals(7, told().size)
        tap("5 steps")
        assertEquals(listOf("Today", "Added, 5 steps, 8:02 AM"), told())
    }

    @Test
    fun `where nothing happened yet the page says what will show there, and goes back to the details`() = inDetails {
        tap("Activity")
        onNodeWithText("No activity yet").assertIsDisplayed()
        onNodeWithText("Steps you add and complete show here.").assertIsDisplayed()

        goBack()
        onNodeWithText("Delete roadmap").assertIsDisplayed()
    }

    @Test
    fun `a name is written as its field is left, and one that is blank or refused gives way to the old one`() = inDetails {
        type("Renamed roadmap", "Name")
        assertEquals("Big roadmap", title)
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        assertEquals("Renamed roadmap", title)

        type(" ", "Name")
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        assertEquals("Renamed roadmap", title)

        store.writes = false
        type("Lost name", "Name")
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        onNode(hasSetTextAction()).assertTextEquals("Name", "Renamed roadmap")

        store.writes = true
        type("Last name", "Name")
        goBack()
        assertEquals("Last name", title)
    }

    @Test
    fun `the folder is chosen under the name once there is one, and goes on with what others do to it`() = inDetails {
        onNodeWithText("Folder").assertDoesNotExist()

        store.changeFolders { listOf(FakeFolder("work", "Work"), FakeFolder("health", "Health")) }
        waitForIdle()
        onNode(hasText("Folder") and hasText("No folder")).assertIsDisplayed()
        tap("Folder")
        assertEquals(listOf("Health", "Work", "No folder"), choices())
        tap("Work")
        assertEquals("work", store.moment.roadmaps.single().folder)
        onNode(hasText("Folder") and hasText("Work")).assertIsDisplayed()

        store.changeFolders { folders -> folders.map { if (it.id == "work") it.copy(name = "Office") else it } }
        waitForIdle()
        onNode(hasText("Folder") and hasText("Office")).assertIsDisplayed()

        store.refusal = Refusal.FolderGone
        tap("Folder")
        onNode(hasAnyAncestor(isPopup()) and hasText("Office") and hasClickAction()).performClick()
        waitForIdle()
        onNodeWithText("The folder was deleted elsewhere.").assertDoesNotExist()
        tap("Folder")
        tap("Health")
        onNodeWithText("The folder was deleted elsewhere.").assertIsDisplayed()
        onNode(hasText("Folder") and hasText("Office")).assertIsDisplayed()

        store.refusal = null
        tap("Folder")
        tap("No folder")
        assertEquals(null, store.moment.roadmaps.single().folder)
    }

    @Test
    fun `a roadmap that a step owns has no folder of its own to choose`() = inDetails {
        store.changeFolders { listOf(FakeFolder("work", "Work")) }
        say { it.copy(isOwned = true) }
        waitForIdle()

        onNodeWithText("Folder").assertDoesNotExist()
    }

    @Test
    fun `one that a step owns has neither a name nor an end here, and the guides above are counted`() = inDetails {
        runOnUiThread { say { it.copy(isOwned = true, above = listOf(GuideAbove("Life", "Be kind."), GuideAbove(null, "Rest."))) } }
        waitForIdle()

        onNodeWithText("Name").assertDoesNotExist()
        onNodeWithText("Delete roadmap").assertDoesNotExist()
        onNodeWithContentDescription("Guides, +2 from above").assertExists()
        tap("Guides")
        for (words in listOf("A step a day.", "Life · from above", "Be kind.", "Untitled roadmap · from above", "Rest.")) {
            onNodeWithText(words).assertIsDisplayed()
        }
    }

    @Test
    fun `the steps are ordered as a person picks, and a roadmap is deleted only once that is confirmed`() = inDetails {
        tap("Order")
        tap("Newest first")
        onNodeWithText("Newest first").assertIsDisplayed()

        tap("Delete roadmap")
        onNodeWithText("Delete Big roadmap?").assertIsDisplayed()
        assertEquals(1, store.moment.roadmaps.size)
        onAllNodesWithText("Delete roadmap").onLast().performClick()
        waitForIdle()
        assertEquals(0, store.moment.roadmaps.size)
    }

    @Test
    fun `a guide is written with a tick, over nothing that is too long, and asks before it goes`() = inDetails {
        val readers = "Your agents and people you share this roadmap with can read the guide."
        tap("Guide")
        onNodeWithText(readers).assertDoesNotExist()
        seat = SharingSeat(isSignedIn = true)
        waitForIdle()
        onNodeWithText(readers).assertIsDisplayed()
        tapSymbol("Edit")
        onNodeWithContentDescription("Save").assertIsNotEnabled()
        type("a".repeat(600), "What are you working toward?")
        onNodeWithText("400 left").assertIsDisplayed()
        type("a".repeat(1_012), "What are you working toward?")
        onNodeWithText("12 over").assertIsDisplayed()
        onNodeWithContentDescription("Save").assertIsNotEnabled()

        goBack()
        onNodeWithText("Discard draft?").assertIsDisplayed()
        tap("Cancel")
        type("Two steps a day.", "What are you working toward?")
        tapSymbol("Save")
        assertEquals("Two steps a day.", about.guide)
        onNodeWithContentDescription("Edit").assertIsDisplayed()

        tapSymbol("Edit")
        type("Nothing", "What are you working toward?")
        tapSymbol("Discard changes")
        tap("Discard")
        onNodeWithText("Two steps a day.").assertIsDisplayed()
        assertEquals("Two steps a day.", about.guide)
    }

    @Test
    fun `a guide that is not saved outlives the end of the app, and a save that fails`() = inDetails { restoration ->
        tap("Guide")
        tapSymbol("Edit")
        type("Two steps a day.", "What are you working toward?")
        runOnUiThread { work = newWork() }
        restoration.emulateSaveAndRestore()
        waitForIdle()

        store.writes = false
        tapSymbol("Save")
        onNodeWithText("Two steps a day.").assertIsDisplayed()
        onNodeWithContentDescription("Save").assertIsEnabled()
        store.writes = true
        tapSymbol("Save")
        assertEquals("Two steps a day.", about.guide)
    }

    @Test
    fun `words over the guide of a roadmap that is deleted elsewhere can be copied until they are let go`() = inDetails { restoration ->
        val field = "What are you working toward?"
        tap("Guide")
        tapSymbol("Edit")
        type("Two steps a day.", field)
        store.change { emptyList() }
        waitForIdle()
        onNodeWithText("The roadmap was deleted elsewhere. Copy your words to keep them.").assertIsDisplayed()
        onNodeWithContentDescription("Save").assertDoesNotExist()

        type("Two steps a day, or three.", field)
        restoration.emulateSaveAndRestore()
        waitForIdle()
        tapSymbol("Copy")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("Two steps a day, or three.", clipboard.primaryClip?.getItemAt(0)?.text)

        goBack()
        tap("Discard")
        onNodeWithText("No roadmaps yet").assertIsDisplayed()
    }

    @Test
    fun `a guide that nobody has typed in closes with its roadmap`() = inDetails {
        tap("Guide")
        tapSymbol("Edit")
        store.change { emptyList() }
        waitForIdle()
        onNodeWithText("No roadmaps yet").assertIsDisplayed()
    }

    @Test
    fun `an editor that nobody has typed in shows the guide as it stands, and none is asked for`() = inDetails {
        tap("Guide")
        tapSymbol("Edit")
        runOnUiThread { say { it.copy(guide = "Three steps a day.") } }
        waitForIdle()
        onNodeWithText("Three steps a day.").assertIsDisplayed()

        type("", "What are you working toward?")
        tapSymbol("Save")
        onNodeWithText("No guide yet").assertIsDisplayed()
        tap("Add guide")
        type("  ", "What are you working toward?")
        onNodeWithContentDescription("Save").assertIsNotEnabled()
        goBack()
        onNodeWithText("No guide yet").assertIsDisplayed()
    }

    @Test
    fun `a kind is added, named at once, and takes a free colour`() = inDetails {
        tap("Kinds")
        tap("Add kind")
        onNode(hasSetTextAction() and hasText("Name")).assertIsFocused()
        type("Learn", "Name")
        type("Things to know", "What belongs here?")
        onNodeWithText("In use by Build").assertIsDisplayed()
        onNodeWithText("In use").assertIsDisplayed()

        tap("Gold")
        assertEquals(LegendKind("kind 1", Kind(Hue.Gold, "Learn"), "Things to know", isRemovable = true), about.kinds.last())
        type("Things to learn", "What belongs here?")
        goBack()
        wait(seconds = 1)
        assertEquals("Things to learn", about.kinds.last().description)
        onNodeWithText("Learn").assertIsDisplayed()
    }

    @Test
    fun `a hue without a kind keeps its page through another colour, and words make a kind of it`() = inDetails {
        tap("Kinds")
        tap("Sky")
        tap("Gold")
        onNodeWithText("What belongs here?").assertIsDisplayed()

        type("Learn", "Name")
        goBack()
        wait(seconds = 1)
        assertEquals(Kind(Hue.Gold, "Learn"), about.kinds[1].kind)
    }

    @Test
    fun `only a kind that no step wears can be deleted, and six are all`() = inDetails {
        tap("Kinds")
        tap("Edit")
        onNodeWithText("A kind that steps wear can’t be removed.").assertIsDisplayed()
        onNodeWithContentDescription("Delete Build?").assertDoesNotExist()
        tapSymbol("Delete Rest?")
        tap("Cancel")
        assertEquals(3, about.kinds.size)

        tapSymbol("Done")
        onNodeWithContentDescription("Delete Rest?").assertDoesNotExist()
        does("Delete", "Rest")
        tap("Delete kind")
        assertEquals(listOf("build", null), about.kinds.map { it.id })

        runOnUiThread { say { it.copy(nextHue = null) } }
        waitForIdle()
        onNodeWithText("Add kind").assertDoesNotExist()
        onNodeWithText("A roadmap has up to six kinds.").assertIsDisplayed()
    }

    @Test
    fun `a swipe asks before it deletes a kind that no step wears, and moves no other`() = inDetails {
        tap("Kinds")
        onNodeWithContentDescription("Delete Rest?").assertDoesNotExist()

        onNode(hasText("Build") and hasClickAction()).performTouchInput { swipeLeft() }
        waitForIdle()
        onNodeWithText("Delete Build?").assertDoesNotExist()
        onNodeWithText("A kind that steps wear can’t be removed.").assertIsDisplayed()

        onNode(hasText("Rest") and hasClickAction()).performTouchInput { swipeLeft() }
        waitForIdle()
        onNodeWithText("Delete Rest?").assertIsDisplayed()
        tap("Cancel")
        assertEquals(3, about.kinds.size)

        onNode(hasText("Rest") and hasClickAction()).performTouchInput { longClick() }
        waitForIdle()
        tap("Delete")
        tap("Delete kind")
        assertEquals(listOf("build", null), about.kinds.map { it.id })
    }

    @Test
    fun `the kinds lead back to where they were opened, the roadmap's details or a step`() = inDetails {
        tap("Kinds")
        onNodeWithText("Export").assertDoesNotExist()
        goBack()
        onNodeWithText("Export").assertIsDisplayed()

        goBack()
        does("Edit", "First task")
        tap("Kind")
        tap("Edit kinds…")
        onNodeWithText("Things you make").assertIsDisplayed()
        goBack()
        onNodeWithText("Requires").assertIsDisplayed()
    }

    @Test
    fun `a roadmap is written to the place a person picks, and a failure is told`() = inDetails {
        val place = Uri.parse("content://documents/plan")
        val written = ByteArrayOutputStream()
        val resolver = shadowOf(activity!!.contentResolver)
        val pick = {
            tap("Export")
            val asked = shadowOf(activity).nextStartedActivityForResult
            runOnUiThread { shadowOf(activity).receiveResult(asked.intent, Activity.RESULT_OK, Intent().setData(place)) }
            asked.intent
        }

        resolver.registerOutputStream(place, written)
        val intent = pick()
        waitUntilSo { written.size() > 0 }
        assertEquals(listOf(Intent.ACTION_CREATE_DOCUMENT, "text/markdown", "Big roadmap.md"), intent.run { listOf(action, type, getStringExtra(Intent.EXTRA_TITLE)) })
        assertEquals("# Big roadmap", written.toString())

        resolver.registerOutputStream(place, object : OutputStream() {
            override fun write(byte: Int) = throw IOException("full")
        })
        pick()
        waitFor(hasText("The file couldn’t be saved."))
    }
}
