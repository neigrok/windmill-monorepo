package works.windmill.roadmap.sharing

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.runAndroidComposeUiTest
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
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
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.copy
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Fork
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.type
import works.windmill.roadmap.wait

@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
class PastedLinkTest {
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap("big", "Big roadmap", listOf(FakeStep("only", "Only task"))),
            FakeRoadmap("small", "Small roadmap", listOf(FakeStep("up", opens = OpenedRoadmap("deep")))),
            FakeRoadmap("deep", "Deep roadmap", listOf(FakeStep("one")), under = "small"),
            FakeRoadmap("leading", "Leading roadmap", listOf(FakeStep("back", opens = OpenedRoadmap("big"))), under = "small"),
        ),
    )
    private val original = FakeRoadmap("original", "Original roadmap", listOf(FakeStep("task")))
    private var seat by mutableStateOf(SharingSeat(isSignedIn = true))
    private val signIns = mutableListOf<SharingWish>()

    // Another one is what the app has after Android has ended it.
    private var work by mutableStateOf(newWork())

    private fun newWork() = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    private val opened get() = store.steps("big").single().opens?.id

    @Before
    fun `the empty activity is known, and someone shows a roadmap`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")

        store.shared.known["original"] = original
    }

    // The list of the roadmaps that the only step may open.
    private fun inList(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, sharing = seat)) }
            }
            tap("Only task")
            tapSymbol("Open the menu")
            tap("Edit details")
            tap("Roadmap")
            steps(restoration)
        }

    private fun AndroidComposeUiTest<ComponentActivity>.paste(words: String) {
        copy(words)
        tap("A copied link")
    }

    private fun AndroidComposeUiTest<ComponentActivity>.stands(words: String) = onNodeWithText(words).assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.isGone(words: String) = onNodeWithText(words).assertDoesNotExist()

    private fun signedOut(isOffline: Boolean = false) = SharingSeat(isOffline = isOffline, onSignIn = signIns::add)

    @Test
    fun `a link to one of the person's own chooses it, and one that leads back shows its row and says why`() = inList {
        type("small", "Find a roadmap")
        paste("https://windmill.works/t/leading")
        onNodeWithText("Leading roadmap").assertIsDisplayed()
        onAllNodesWithText("Opens this roadmap").assertCountEquals(2)
        isGone("Pasted link")

        paste("https://windmill.works/t/deep")
        assertEquals("deep", opened)
        assertEquals(emptyList<String>(), store.shared.lookedAt)
    }

    @Test
    fun `on a small phone what is said of a link comes into sight`() {
        RuntimeEnvironment.setQualifiers("en-w320dp-h480dp-mdpi")

        inList {
            onNode(hasScrollToNodeAction()).performScrollToNode(hasText("A copied link"))
            paste("https://windmill.works/t/unknown")
            stands("No roadmap you can read is at that address.")
        }
    }

    @Test
    fun `somebody else's roadmap is copied first, and the copy can be chosen once it is here`() = inList {
        paste("https://windmill.works/t/original")
        stands("Original roadmap")
        stands("Someone else’s · you can read it")
        onNode(hasText("Original roadmap") and hasClickAction()).assertDoesNotExist()

        store.shared.held = CompletableDeferred()
        tap("Fork roadmap")
        onNodeWithText("Forking…").assertIsNotEnabled()
        store.shared.held?.complete(Unit)
        wait(seconds = 1)
        assertEquals(listOf("roadmap 1" to ForkEnd.Made("roadmap 1")), store.shared.asked.map { it.copyId to it.end })
        stands("Forking…")
        isGone("Pasted link")

        store.change { it + FakeRoadmap("roadmap 1", "Original roadmap", listOf(FakeStep("copied"))) }
        wait(seconds = 1)
        isGone("Forking…")
        assertEquals(emptyList<String>(), store.shared.lookedAt)
        tap("Original roadmap")
        assertEquals("roadmap 1", opened)
    }

    @Test
    fun `a copy that does not come is waited for a while, and then no more`() = inList {
        paste("https://windmill.works/t/original")
        tap("Fork roadmap")
        wait(seconds = 1)
        mainClock.advanceTimeBy(14_000)
        stands("Forking…")
        mainClock.advanceTimeBy(2_000)
        isGone("Forking…")
    }

    @Test
    fun `a copy is under way until its own end comes, whatever became of the one that was asked for before it`() = inList {
        store.shared.known["another"] = FakeRoadmap("another", "Another roadmap", listOf(FakeStep("task")))
        val first = CompletableDeferred<Unit>()
        val second = CompletableDeferred<Unit>()

        paste("https://windmill.works/t/original")
        store.shared.held = first
        tap("Fork roadmap")
        paste("https://windmill.works/t/another")
        store.shared.held = second
        tap("Fork roadmap")

        first.complete(Unit)
        wait(seconds = 1)
        assertEquals(listOf("roadmap 1"), store.shared.asked.map(Fork::copyId))
        stands("Another roadmap")
        stands("Forking…")

        second.complete(Unit)
        wait(seconds = 1)
        assertEquals(listOf("roadmap 1", "roadmap 2"), store.shared.asked.map(Fork::copyId))
        isGone("Another roadmap")
        stands("Forking…")
    }

    @Test
    fun `what stands against a link is said beneath it for as long as it does`() = inList {
        paste("John Doe")
        stands("No roadmap you can read is at that address.")

        store.shared.known["original"] = original.copy(awaits = Awaits.Network)
        paste("https://windmill.works/t/original")
        isGone("No roadmap you can read is at that address.")
        stands("Needs a connection")

        store.shared.known["original"] = original.copy(awaits = Awaits.Answers)
        waitForIdle()
        isGone("Needs a connection")
        stands("Still syncing")
        store.shared.known["original"] = original.copy(awaits = Awaits.SignIn)
        waitForIdle()
        stands("Sign in to open this roadmap.")
        isGone("Fork roadmap")

        store.shared.known["original"] = original.copy(title = null)
        waitForIdle()
        stands("Untitled roadmap")
        stands("Fork roadmap")

        store.shared.known["original"] = original.copy(isRead = false)
        waitForIdle()
        stands("Couldn’t load this roadmap")
        isGone("Fork roadmap")

        // Its owner takes it back.
        store.shared.known -= "original"
        waitForIdle()
        isGone("Fork roadmap")
        stands("No roadmap you can read is at that address.")
    }

    @Test
    fun `after no answer the same copy is asked for again, after a refusal another one, and nobody is told to try what cannot work`() = inList {
        paste("https://windmill.works/t/original")
        val failed = "Couldn’t fork this roadmap. Try again."

        store.shared.end = ForkEnd.Unknown
        tap("Fork roadmap")
        stands(failed)
        seat = SharingSeat(isSignedIn = true, isOffline = true)
        waitForIdle()
        stands("Forking needs a connection.")
        seat = SharingSeat(isSignedIn = true)
        waitForIdle()

        store.shared.end = ForkEnd.Refused
        tap("Fork roadmap")
        stands(failed)
        store.shared.end = ForkEnd.NoSource
        tap("Fork roadmap")
        isGone(failed)
        stands("This roadmap can’t be opened")

        store.shared.end = null
        tap("Fork roadmap")
        isGone("This roadmap can’t be opened")
        assertEquals(listOf("roadmap 1", "roadmap 1", "roadmap 2", "roadmap 2"), store.shared.asked.map(Fork::copyId))
    }

    @Test
    fun `without the network or an account nothing is asked, and a sign-in is offered to whoever needs one`() = inList {
        seat = signedOut(isOffline = true)
        paste("https://windmill.works/t/original")
        isGone("Forking needs a connection.")
        tap("Sign in to fork")
        stands("Forking needs a connection.")
        assertEquals(emptyList<SharingWish>(), signIns)

        seat = signedOut()
        waitForIdle()
        isGone("Forking needs a connection.")
        tap("Sign in to fork")
        assertEquals(listOf(SharingWish.Fork), signIns)
        assertEquals(emptyList<Fork>(), store.shared.asked)

        // The service takes a credential no more that the phone still holds.
        seat = SharingSeat(isSignedIn = true, onSignIn = signIns::add)
        store.shared.end = ForkEnd.SignedOut
        tap("Fork roadmap")
        assertEquals(listOf(SharingWish.Fork, SharingWish.Fork), signIns)
        stands("Fork roadmap")
        isGone("Couldn’t fork this roadmap. Try again.")
    }

    @Test
    fun `a copy that failed as the last one did is told in a line of its own, which TalkBack says too`() = inList {
        val failed = { onNodeWithText("Couldn’t fork this roadmap. Try again.").fetchSemanticsNode().id }
        paste("https://windmill.works/t/original")
        store.shared.end = ForkEnd.Unknown
        tap("Fork roadmap")
        val first = failed()

        tap("Fork roadmap")
        assertNotEquals(first, failed())
    }

    @Test
    fun `a link outlives the app, and is let go of as the page closes`() = inList { restoration ->
        paste("https://windmill.works/t/original")
        store.shared.end = ForkEnd.Unknown
        tap("Fork roadmap")

        runOnUiThread { work = newWork() }
        restoration.emulateSaveAndRestore()
        waitForIdle()
        stands("Original roadmap")
        assertEquals(listOf("original"), store.shared.lookedAt)
        tap("Fork roadmap")
        assertEquals(listOf("roadmap 1", "roadmap 1"), store.shared.asked.map(Fork::copyId))

        goBack()
        wait(seconds = 1)
        assertEquals(emptyList<String>(), store.shared.lookedAt)
    }

    @Test
    fun `a roadmap that turns out to be the person's own stands among theirs`() = inList {
        paste("https://windmill.works/t/original")
        stands("Pasted link")

        store.change { it + FakeRoadmap("original", "Original roadmap", listOf(FakeStep("own"))) }
        wait(seconds = 1)
        isGone("Pasted link")
        isGone("Fork roadmap")
        tap("Original roadmap")
        assertEquals("original", opened)
    }
}
