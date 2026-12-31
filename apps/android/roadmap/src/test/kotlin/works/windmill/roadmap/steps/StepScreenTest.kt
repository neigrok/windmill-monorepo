package works.windmill.roadmap.steps

import android.content.ComponentName
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.runAndroidComposeUiTest
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.test.UnconfinedTestDispatcher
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
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.closeSheet
import works.windmill.roadmap.does
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Beside
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Sharing
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Subtask
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.type
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class StepScreenTest {
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap(
                "big",
                "Big roadmap",
                listOf(
                    FakeStep("one", "First task", "Bring the ladder", addedAt = Instant.parse("2030-01-30T09:41:00Z")),
                    FakeStep("two", "Second task", hue = Hue.Olive, after = setOf("one")),
                    FakeStep("three", "Third task", after = setOf("two")),
                    FakeStep("four", "Fourth task"),
                ),
            ),
        ),
    )

    // Another one is what the app has after Android has ended it.
    private var work by mutableStateOf(newWork())

    private fun newWork() = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    private fun step(id: String) = store.steps("big").single { it.id == id }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val clock = Clock.fixed(Instant.parse("2030-01-31T12:00:00Z"), ZoneOffset.UTC)
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, clock = clock)) }
            }
            waitForIdle()
            steps(restoration)
        }

    @Test
    fun `words outlive the end of the app, and are saved with one tick`() = inRoom { restoration ->
        tap("First task")
        tap("Bring the ladder")
        type("Bring the long ladder", "Description")
        type("Buy nails", "New subtask")
        wait(seconds = 2)
        assertEquals(Typed("Bring the long ladder", "Bring the ladder"), store.drafts.getValue("one").description)

        runOnUiThread { work = newWork() }
        restoration.emulateSaveAndRestore()
        waitForIdle()
        onNodeWithText("Bring the long ladder").assertIsDisplayed()
        onNodeWithText("Buy nails").assertIsDisplayed()

        tapSymbol("Save")
        assertEquals("Bring the long ladder", step("one").description)
        assertEquals(listOf("Buy nails"), step("one").beside.subtasks.map { it.label })
        assertEquals(emptyMap<String, StepWords>(), store.drafts)
        onNodeWithText("Complete").assertIsDisplayed()
    }

    @Test
    fun `words are kept as the app is left, before they have rested`() = inRoom {
        tap("First task")
        type("Buy nails", "New subtask")
        assertEquals(emptyMap<String, StepWords>(), store.drafts)

        runOnUiThread { (activity!!.lifecycle as LifecycleRegistry).currentState = Lifecycle.State.CREATED }
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("Buy nails", store.drafts.getValue("one").line?.words?.text)
    }

    @Test
    fun `words are kept as the page is left, before they have rested`() = inRoom {
        // Nothing rests here, since no time passes for the work.
        runOnUiThread { work = RoadmapWork(store, CoroutineScope(UnconfinedTestDispatcher())) }
        tap("First task")
        type("Buy nails", "New subtask")
        assertEquals(emptyMap<String, StepWords>(), store.drafts)

        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
        assertEquals("Buy nails", store.drafts.getValue("one").line?.words?.text)
    }

    @Test
    fun `Next saves the line alone, and brings it back where that fails`() = inRoom {
        val next = {
            onNode(hasSetTextAction() and hasText("Buy nails")).performImeAction()
            waitForIdle()
        }
        tap("First task")
        type("My task", "Name this step")
        type("Buy nails", "New subtask")

        store.writes = false
        next()
        onNodeWithText("Buy nails").assertIsDisplayed()
        onNodeWithText("Couldn’t save. Your words are still here.").assertIsDisplayed()

        store.writes = true
        next()
        assertEquals(listOf("Buy nails"), step("one").beside.subtasks.map { it.label })
        assertEquals("First task", step("one").title)
        assertEquals(StepWords(name = Typed("My task", "First task")), store.drafts.getValue("one"))
    }

    @Test
    fun `lines that could not be saved while the next was typed all wait, after the end of the app too, and come back in turn`() =
        inRoom { restoration ->
            val next = { words: String ->
                onNode(hasSetTextAction() and hasText(words)).performImeAction()
                waitForIdle()
            }
            tap("First task")
            store.writes = false

            for ((sent, then) in listOf("Buy nails" to "Buy screws", "Buy screws" to "Buy paint")) {
                if (sent == "Buy nails") type(sent, "New subtask")
                val answer = CompletableDeferred<Unit>()
                store.held = answer
                next(sent)
                type(then, "New subtask")
                answer.complete(Unit)
                waitForIdle()
            }
            onNodeWithText("Couldn’t save. Your words are still here.").assertIsDisplayed()
            wait(seconds = 2)

            val kept = store.drafts.getValue("one")
            assertEquals("Buy paint" to listOf("Buy nails", "Buy screws"), kept.line?.words?.text to kept.waiting.map { it.words.text })

            store.writes = true
            store.held = null
            runOnUiThread { work = newWork() }
            restoration.emulateSaveAndRestore()
            waitForIdle()
            for (words in listOf("Buy paint", "Buy nails", "Buy screws")) next(words)

            assertEquals(listOf("Buy paint", "Buy nails", "Buy screws"), step("one").beside.subtasks.map { it.label })
            assertEquals(emptyMap<String, StepWords>(), store.drafts)
        }

    @Test
    fun `a step deleted here takes its unsaved words along`() = inRoom {
        tap("Fourth task")
        type("Buy nails", "New subtask")
        tapSymbol("Open the menu")
        tap("Delete step")
        tap("Delete step")
        wait(seconds = 2)

        onNodeWithText("Big roadmap").assertIsDisplayed()
        assertEquals(emptyMap<String, StepWords>(), store.drafts)
    }

    @Test
    fun `a save that fails keeps the words, and says so`() = inRoom {
        store.writes = false
        tap("First task")
        type("Buy nails", "New subtask")
        tapSymbol("Save")
        onNodeWithText("Couldn’t save. Your words are still here.").assertIsDisplayed()
        onNodeWithText("Buy nails").assertIsDisplayed()

        store.writes = true
        tapSymbol("Save")
        assertEquals(listOf("Buy nails"), step("one").beside.subtasks.map { it.label })
    }

    @Test
    fun `a line renamed elsewhere meanwhile is told of, and what is typed takes its place only when saved`() = inRoom {
        tap("First task")
        type("My task", "Name this step")
        runOnUiThread { store.change("big") { steps -> steps.map { if (it.id == "one") it.copy(title = "Their task") else it } } }
        waitForIdle()

        onNodeWithText("This is now “Their task”. Save again to use your words.").assertIsDisplayed()
        assertEquals("Their task", step("one").title)
        tapSymbol("Save")
        assertEquals("My task", step("one").title)
    }

    @Test
    fun `Back asks before a description goes, and keeps a line without a word`() = inRoom {
        tap("First task")
        type("Buy nails", "New subtask")
        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
        assertEquals("Buy nails", store.drafts.getValue("one").line?.words?.text)

        tap("First task")
        tap("Bring the ladder")
        type("Bring nothing", "Description")
        goBack()
        onNodeWithText("Discard changes?").assertIsDisplayed()
        tap("Cancel")
        onNodeWithText("Bring nothing").assertIsDisplayed()

        goBack()
        tap("Discard changes")
        onNodeWithText("Big roadmap").assertIsDisplayed()
        assertEquals("Bring the ladder", step("one").description)
        assertEquals(emptyMap<String, StepWords>(), store.drafts)
    }

    @Test
    fun `Next saves one subtask after another, a copied address makes a link, and an empty line ends it`() = inRoom {
        tap("First task")
        for (words in listOf("Buy nails", "Buy screws", "https://example.com/wood")) {
            type(words, "New subtask")
            onNode(hasSetTextAction() and hasText(words)).performImeAction()
            waitForIdle()
        }

        assertEquals(listOf("Buy nails", "Buy screws"), step("one").beside.subtasks.map { it.label })
        assertEquals(listOf("https://example.com/wood"), step("one").beside.links.map { it.link.url })
        onNodeWithContentDescription("New subtask").assertIsDisplayed()
    }

    @Test
    fun `a step that others read by its link says under what is only its owner's that nobody else sees it`() = inRoom {
        tap("First task")
        onNodeWithText("Only you").assertDoesNotExist()

        store.change { roadmaps -> roadmaps.map { it.copy(sharing = Sharing("https://windmill.works/t/big")) } }
        waitForIdle()
        onNodeWithText("Only you").assertIsDisplayed()
    }

    @Test
    fun `a line becomes the note where there is none, and a note left without a word asks before it goes`() = inRoom {
        tap("First task")
        type("Ask the neighbour", "New subtask")
        tapSymbol("Make this a note")
        tapSymbol("Save")
        assertEquals("Ask the neighbour", step("one").beside.note)

        tap("Ask the neighbour")
        type("", "Note")
        tapSymbol("Save")
        onNodeWithText("Delete this note?").assertIsDisplayed()
        assertEquals("Ask the neighbour", step("one").beside.note)
        tap("Delete note")
        assertEquals("", step("one").beside.note)
    }

    @Test
    fun `a subtask is ticked at a tap, renamed where it stands and deleted at once`() = inRoom {
        val nails = Subtask("nails", "Buy nails", isDone = false)
        val screws = Subtask("screws", "Buy screws", isDone = false)
        runOnUiThread {
            store.change("big") { all -> all.map { if (it.id == "one") it.copy(beside = Beside(subtasks = listOf(nails, screws))) else it } }
        }
        waitForIdle()
        tap("First task")

        tap("Buy nails")
        does("Rename", "Buy nails")
        type("Buy long nails", "New subtask")
        tapSymbol("Save")
        does("Delete", "Buy screws")

        assertEquals(listOf(Subtask("nails", "Buy long nails", isDone = true)), step("one").beside.subtasks)
    }

    @Test
    fun `a step is completed at its foot, taken back there, and reset from its menu once that has passed`() = inRoom {
        tap("First task")
        onNodeWithText("Build · Unlocks Second task", substring = true).assertExists()
        tap("Complete")
        onNodeWithText("Reset").assertIsDisplayed()
        wait(seconds = 3)
        onNodeWithText("Reset").assertDoesNotExist()
        onNodeWithText("Opened Second task", substring = true).assertIsDisplayed()

        tapSymbol("Open the menu")
        onNodeWithText("Returns 1 step to Locked").assertIsDisplayed()
        tap("Reset")
        assertNull(step("one").doneAt)
    }

    @Test
    fun `the steps on both sides are pages of their own, and Back goes the same way`() = inRoom {
        tap("First task")
        onNodeWithText("Unlocks Second task", substring = true).performClick()
        tap("Second task")
        onNodeWithText("Learn · Needs First task").assertIsDisplayed()
        // What it waits for is a way back to a page that lies beneath.
        tap("First task")
        goBack()
        onNodeWithText("Big roadmap").assertIsDisplayed()
    }

    @Test
    fun `a step deleted elsewhere closes, and stays while words are typed on it`() = inRoom {
        tap("Fourth task")
        type("Buy nails", "New subtask")
        runOnUiThread { store.change("big") { steps -> steps.filter { it.id != "four" } } }
        waitForIdle()
        onNodeWithText("The step was deleted elsewhere.").assertIsDisplayed()
        onNodeWithText("Buy nails").assertIsDisplayed()

        tapSymbol("Discard changes")
        waitForIdle()
        onNodeWithText("Big roadmap").assertIsDisplayed()
    }

    @Test
    fun `details change the kind, the steps on both sides and the name`() = inRoom {
        does("Edit", "Second task")
        tap("Kind")
        tap("Milestone")
        assertEquals(Hue.Gold, step("two").hue)

        tap("Requires")
        onNodeWithText("1 comes after this").assertIsDisplayed()
        tap("Fourth task")
        assertEquals(setOf("one", "four"), step("two").after)
        tap("First task")
        assertEquals(setOf("four"), step("two").after)
        // It was linked as the list was opened, and keeps its place there.
        val places = listOf("First task", "Fourth task").map { onNodeWithText(it).fetchSemanticsNode().boundsInRoot.top }
        assertEquals(places.sorted(), places)

        goBack()
        type("Renamed task", "Name")
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        assertEquals("Renamed task", step("two").title)
        type(" ", "Name")
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        onNode(hasSetTextAction()).assertTextEquals("Name", "Renamed task")

        type("Last name", "Name")
        closeSheet()
        assertEquals("Last name", step("two").title)
        onNodeWithText("Big roadmap").assertIsDisplayed()
    }

    @Test
    fun `the details of the only step show what it could require and open, and lead to neither`() = inRoom {
        store.change("big") { steps -> steps.take(1) }
        waitForIdle()
        does("Edit", "First task")

        for (list in listOf("Requires", "Opens")) onNodeWithText(list).assertIsNotEnabled().assertHasNoClickAction()
    }

    @Test
    fun `a link of the step is added, renamed and deleted, and no other text is taken for one`() = inRoom {
        does("Edit", "First task")
        tap("Links")
        tap("New link")
        type("the shop", "New link")
        onNodeWithContentDescription("Save").assertIsNotEnabled()
        goBack()
        onNode(hasSetTextAction()).assertDoesNotExist()

        tap("New link")
        type("https://example.com/shop", "New link")
        onNode(hasSetTextAction()).performImeAction()
        waitForIdle()
        val link = StepLink("https://example.com/shop", "", "example.com", opens = "https://example.com/shop")
        assertEquals(listOf(link), step("one").links)

        does("Rename", "example.com")
        type("Hardware", "Title")
        tapSymbol("Save")
        assertEquals(listOf("Hardware"), step("one").links.map { it.title })
        does("Delete", "Hardware")
        assertEquals(emptyList<StepLink>(), step("one").links)
    }

    @Test
    fun `what stands in the line at the press is saved, though its last letters are not read yet`() = inRoom {
        does("Edit", "First task")
        tap("Links")
        tap("New link")
        type("https://example.com/shop", "New link")
        val read = CompletableDeferred<Unit>()
        store.readsAddress = read
        type("https://example.com/shop/nails", "New link")
        tapSymbol("Save")
        read.complete(Unit)
        waitForIdle()

        assertEquals(listOf("https://example.com/shop/nails"), step("one").links.map { it.url })
    }

    @Test
    fun `the history tells when a step was done and when it was added, by the day`() = inRoom {
        tap("First task")
        tap("Complete")
        wait(seconds = 3)
        tapSymbol("Open the menu")
        tap("History")

        for (words in listOf("Today", "Completed", "12:00 PM", "Yesterday", "Added", "9:41 AM")) {
            onNodeWithText(words).assertIsDisplayed()
        }
        goBack()
        onNodeWithText("First task").assertIsDisplayed()
    }
}
