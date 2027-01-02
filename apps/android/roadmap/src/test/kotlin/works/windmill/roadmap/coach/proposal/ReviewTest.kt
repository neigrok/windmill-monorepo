package works.windmill.roadmap.coach.proposal

import android.content.ClipboardManager
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.runAndroidComposeUiTest
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.coach.Read
import works.windmill.coach.answered
import works.windmill.coach.question
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.unwholeTexts
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.coach.ChatSubject
import works.windmill.roadmap.coach.CoachFake
import works.windmill.roadmap.coach.FakeChat
import works.windmill.roadmap.coach.FakeProposal
import works.windmill.roadmap.coach.RoadmapPart
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.proposedGraph
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ReviewTest {
    private val steps = listOf(FakeStep("task", "Big task"), FakeStep("last", "Last task", after = setOf("task")))
    private val big = FakeRoadmap("big", "Big roadmap", steps)
    private val store = RoadmapFake(listOf(big))

    private val changes = listOf(
        ProposedDetails(ProposedChange("New task", Headline.Adds), "new", requires = listOf(NamedStep("Big task"))),
        ProposedDetails(ProposedChange("Last task", Headline.Describes), "last", described = Rewritten("All day", "Half a day")),
        ProposedDetails(ProposedChange("Big task", Headline.MarksDone), "task", isMarkedDone = true),
        ProposedDetails(ProposedChange("House", Headline.RecolorsKind), isRecoloured = true),
    )
    private val graph = runBlocking {
        val withNew = big.copy(steps = steps + FakeStep("new", "New task", after = setOf("task")))
        proposedGraph(withNew, mapOf("new" to Mark.Comes, "last" to Mark.Changes), mapOf(("task" to "new") to Mark.Comes))
    }
    private val waiting = FakeProposal("p1", Proposal("big", ProposalStanding.Waiting, changes, after = Counts(1, 3)), graph)

    private val asked = question("q1", "Big question", "2030-01-31T10:00:00")
    private val chat = FakeChat(
        "big-talk",
        ChatSubject.OfRoadmap("big", "Big roadmap"),
        listOf(asked, answered("a1", "See what changes.", "2030-01-31T10:00:10", parts = listOf(RoadmapPart.Proposed(waiting.inShort)))),
    )

    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val work = RoadmapWork(store, scope)
    private val coach = CoachFake(scope, listOf(chat), listOf(waiting))

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inTalk(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, coach)) }
            }
            waitForIdle()
            tap("Ask Coach")
            tapSymbol("History")
            tap("Big talk")
            steps(restoration)
        }

    private fun AndroidComposeUiTest<ComponentActivity>.act(words: String) = onNode(hasText(words) and hasClickAction())

    private fun AndroidComposeUiTest<ComponentActivity>.assertGone(vararg words: String) {
        for (gone in words) onAllNodesWithText(gone).assertCountEquals(0)
    }

    // Those of the lines that stand on the screen, from the top down.
    private fun AndroidComposeUiTest<ComponentActivity>.standing(lines: List<String>): List<String> =
        onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Text)).fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .map { node -> node.config[SemanticsProperties.Text].joinToString(" | ") { it.text } }
            .filter { it in lines }

    @Test
    fun `no word of a review breaks at the largest text on a narrow phone, in any language`() {
        val acts = ReviewActs(underWay = null, onApply = {}, onReject = {}, onCopy = {}, onReadAgain = {}, onBack = {})

        val broken = listOf(waiting, waiting.standing(ProposalStanding.Applied)).flatMap { proposal ->
            val read = Read.Told(FoundProposal.Open(proposal))
            unwholeTexts {
                WindmillTheme(Palette.Roadmap) { ReviewPage("p1", read, notRead = "", roadmapTitle = { "Big plan" }, acts, snackbar = {}) }
            }.broken
        }

        assertEquals(emptyList<String>(), broken)
    }

    @Test
    fun `a card names the first three changes, and its review has all of them, on the map and in words`() = inTalk { restoration ->
        val card = listOf("4 suggested changes", "Add New task", "Rewrite Last task’s description", "Mark Big task done", "and 1 more")
        assertEquals(card, standing(card))
        assertGone("Apply")

        tap("Review")
        onNodeWithContentDescription("Graph, 4 suggested changes").assertIsDisplayed()

        tap("Changes")
        val said = listOf(
            "New task | New step",
            "Requires | Big task",
            "Last task | Description rewritten",
            "All day",
            "Half a day",
            "House | Kind recolored",
        )
        assertEquals(said, standing(said))

        restoration.emulateSaveAndRestore()
        assertEquals(said, standing(said))

        goBack()
        act("Review").assertIsDisplayed()
    }

    @Test
    fun `what is applied leaves its review, and its card opens what was done`() = inTalk {
        tap("Review")
        tap("Apply")
        assertEquals(listOf("p1" to ProposalStanding.Applied), coach.decided)
        onNodeWithText("See what changes.").assertIsDisplayed()
        assertGone("Review", "Apply")

        tap("Applied")
        onNodeWithText("4 changes applied").assertIsDisplayed()
        assertGone("Apply", "Reject")

        // Its earlier words stand nowhere else.
        tapSymbol("Copy")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("All day", clipboard.primaryClip?.getItemAt(0)?.text)
    }

    @Test
    fun `a card rejects without a review, and is then a record of what was asked`() = inTalk {
        tap("Reject")
        assertEquals(listOf("p1" to ProposalStanding.Rejected), coach.decided)
        onNodeWithText("Rejected").assertIsDisplayed()
        onNodeWithText("4 suggested changes").assertIsDisplayed()
        assertGone("Reject", "Review")
        act("Rejected").assertDoesNotExist()
    }

    @Test
    fun `whoever goes back to the Board finds the first new step there, though it comes after the nearest`() {
        store.change("big") { it + (1..5).map { number -> FakeStep("later $number", "Later task $number", after = setOf("last")) } }

        inTalk {
            tap("Review")
            tap("Apply")
            store.change("big") { it + FakeStep("new", "New task", after = setOf("later 5")) }
            goBack()
            onNodeWithText("New task").assertIsDisplayed()
        }
    }

    @Test
    fun `while an answer is on its way none other can be given, and what comes of it is told where no review shows it`() = inTalk {
        val isAnswered = CompletableDeferred<Unit>()
        coach.held = isAnswered
        tap("Review")
        tap("Apply")
        act("Reject").assertIsNotEnabled()

        goBack()
        act("Review").assertIsNotEnabled()
        act("Reject").assertIsNotEnabled()

        coach.comesTo = ProposalEnd.Refused(ProposalRefusal.RoadmapArriving)
        isAnswered.complete(Unit)
        wait(seconds = 1)
        onNodeWithText("Your roadmap is still arriving on this phone. Apply again in a moment.").assertIsDisplayed()
        act("Review").assertIsEnabled()
        act("Reject").assertIsEnabled()
        assertEquals(listOf("p1" to ProposalStanding.Applied), coach.decided)
    }

    @Test
    fun `what is not applied keeps its review open, which says why where it can`() = inTalk {
        tap("Review")
        coach.comesTo = ProposalEnd.NotWritten
        tap("Apply")
        onNodeWithText("That wasn’t saved. Try again.").assertIsDisplayed()
        act("Apply").assertIsEnabled()

        coach.comesTo = ProposalEnd.Refused(ProposalRefusal.RoadmapArriving)
        coach.proposed = listOf(waiting.copy(read = waiting.read.copy(refusal = ProposalRefusal.RoadmapArriving)))
        tap("Apply")
        onNodeWithText("Your roadmap is still arriving on this phone. Apply again in a moment.").assertIsDisplayed()
        act("Apply").assertIsEnabled()

        // Nothing can come of it any more, but it can still be put away.
        coach.proposed = listOf(waiting.copy(read = waiting.read.copy(refusal = ProposalRefusal.RoadmapGone)))
        waitForIdle()
        onNodeWithText("The roadmap was deleted elsewhere. Nothing was applied.").assertIsDisplayed()
        act("Apply").assertIsNotEnabled()
        act("Reject").assertIsEnabled()
    }

    @Test
    fun `one that was decided elsewhere meanwhile says so in place of the buttons, and one that is gone says that`() = inTalk {
        tap("Review")
        coach.comesTo = ProposalEnd.Stands(ProposalStanding.Outdated)
        tap("Apply")
        onNodeWithText("The roadmap changed since. Nothing was applied.").assertIsDisplayed()
        assertGone("Apply", "Reject")

        coach.proposed = emptyList()
        waitForIdle()
        onNodeWithText("That proposal is gone").assertIsDisplayed()

        coach.isWhole = false
        waitForIdle()
        onNodeWithText("Try again").assertIsDisplayed()
    }

    @Test
    fun `one whose roadmap is not here has no Graph to show, and its record the words alone`() = inTalk {
        coach.proposed = listOf(waiting.copy(read = waiting.read.copy(refusal = ProposalRefusal.RoadmapGone, hasGraph = false)))
        tap("Review")
        onNodeWithText("New task").assertIsDisplayed()
        onNodeWithText("The roadmap was deleted elsewhere. Nothing was applied.").assertIsDisplayed()
        assertGone("Graph", "Changes", "Couldn’t load this roadmap")

        coach.proposed = listOf(waiting.copy(read = waiting.read.copy(standing = ProposalStanding.Applied, hasGraph = false)))
        waitForIdle()
        onNodeWithText("New task").assertIsDisplayed()
        assertGone("Graph", "Changes", "Apply", "The roadmap was deleted elsewhere. Nothing was applied.")
    }

    @Test
    fun `where the steps cannot be drawn the review says so, and leads to its words`() {
        coach.proposed = listOf(waiting.copy(graph = null))

        inTalk {
            tap("Review")
            onNodeWithText("Couldn’t load this roadmap").assertIsDisplayed()

            // One of the two is the way to the words that always stands over them.
            assertEquals(2, onAllNodes(hasText("Changes") and hasClickAction()).fetchSemanticsNodes().size)
        }
    }
}
