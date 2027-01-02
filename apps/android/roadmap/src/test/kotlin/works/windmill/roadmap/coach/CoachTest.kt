package works.windmill.roadmap.coach

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performTouchInput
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
import works.windmill.coach.AwaitedAnswer
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.FieldKey
import works.windmill.coach.Standing
import works.windmill.coach.answered
import works.windmill.coach.question
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class CoachTest {
    private val big = FakeRoadmap("big", "Big roadmap", listOf(FakeStep("task", "Big task"), FakeStep("next", "Next task")))
    private val small = FakeRoadmap("small", "Small roadmap", listOf(FakeStep("other", "Other task")))
    private val store = RoadmapFake(listOf(big, small))

    private val asked = question("q1", "Big question", "2030-01-31T10:00:00")
    private val ofBig = FakeChat(
        "big-talk",
        ChatSubject.OfRoadmap("big", "Big roadmap"),
        listOf(asked, answered("a1", "Begin with Next task.", "2030-01-31T10:00:10")),
    )
    private val ofTask = FakeChat(
        "task-talk",
        ChatSubject.OfStep("task", "Big task", "big", "Big roadmap"),
        listOf(asked, answered("a1", "It is the big one.", "2030-01-30T10:00:10")),
        "Talk of a task",
    )
    private val ofSmall = FakeChat(
        "small-talk",
        ChatSubject.OfRoadmap("small", "Small roadmap"),
        listOf(asked, answered("a1", "Begin with Next task.", "2030-01-29T10:00:10")),
        "Small talk",
        comesTo = ComesTo.Made(Proposed(2, ProposalStanding.Waiting)),
        goesWithIt = Proposed(2, ProposalStanding.Waiting).goes,
    )

    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val work = RoadmapWork(store, scope)
    private val coach = CoachFake(scope, listOf(ofBig, ofTask, ofSmall))
    private var hasCoach by mutableStateOf(true)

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
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, coach.takeIf { hasCoach })) }
            }
            waitForIdle()
            steps(restoration)
        }

    // The history's rows and the heads between them, from the top down.
    private fun AndroidComposeUiTest<ComponentActivity>.history(): List<String> {
        val titles = listOf("Big talk", "Talk of a task", "Small talk", "Other conversations")

        return titles.flatMap { onAllNodesWithText(it).fetchSemanticsNodes() }
            .sortedBy { it.boundsInRoot.top }
            .map { row -> row.config[SemanticsProperties.Text].joinToString(" | ") { it.text } }
    }

    private fun AndroidComposeUiTest<ComponentActivity>.field(hint: String) = onNode(hasSetTextAction() and hasText(hint))

    @Test
    fun `without Coach a roadmap and its steps have no door to it`() {
        hasCoach = false

        inRoom {
            onAllNodesWithText("Ask Coach").assertCountEquals(0)
            tap("Big task")
            onAllNodesWithText("Ask Coach").assertCountEquals(0)
        }
    }

    @Test
    fun `the foot leads to the field of a chat about what is open, and Back leads to that again`() = inRoom {
        tap("Ask Coach")
        field("Ask or make a change…").assertIsFocused()
        goBack()

        // The keyboard comes with the chat, and not once more with each page that is left for it.
        tap("Ask Coach")
        tapSymbol("History")
        goBack()
        field("Ask or make a change…").assertIsNotFocused()
        goBack()

        tap("Big task")
        tapSymbol("Ask Coach")
        field("Ask about Big task…").assertIsFocused()
        assertEquals(setOf(FieldKey("big"), FieldKey("big", "task")), coach.typed.keys)

        goBack()
        onAllNodesWithText("Ask about Big task…").assertCountEquals(0)
        onNodeWithText("Complete").assertIsDisplayed()
    }

    @Test
    fun `what one could ask stands over the keyboard, and one tap asks it and opens the conversation that it begins`() = inRoom {
        val sent = mutableListOf<String?>()
        coach.calls = CoachCalls(onSend = { field, conversation ->
            sent += "${coach.typed[field]?.text} in $conversation"
            "big-talk"
        })

        tap("Ask Coach")
        tap("Is this realistic?")
        assertEquals(listOf<String?>("Is this realistic? in null"), sent)
        onNodeWithText("Begin with Next task.").assertIsDisplayed()
    }

    @Test
    fun `a chat that opens without a network says that asking needs one`() = inRoom {
        coach.calls = CoachCalls(isOffline = true, onSend = { _, _ -> null })
        tap("Ask Coach")

        onNodeWithText("Asking needs a connection.").assertIsDisplayed()
    }

    @Test
    fun `while Coach answers the foot says what it does, and leads to that answer`() = inRoom {
        coach.calls = CoachCalls(awaited = AwaitedAnswer("task-talk", isStopping = false))
        waitForIdle()
        onNodeWithText("Coach is thinking").assertIsDisplayed()

        coach.tell(ofTask.copy(messages = listOf(asked, answered("a2", "", "2030-01-31T11:00:00", Standing.Working(Ability.ReadSteps)))))
        waitForIdle()
        tap("Reading some steps…")
        onNodeWithText("Big question").assertIsDisplayed()
        onNodeWithText("Ask about Big task…").assertIsDisplayed()
    }

    @Test
    fun `an answer that ended out of sight waits behind the foot until it is seen`() = inRoom {
        coach.unseen = EndedAnswer(FieldKey("big"), "big-talk", hasAnswer = true)
        waitForIdle()
        tap("Answer ready")
        onNodeWithText("Begin with Next task.").assertIsDisplayed()
        assertEquals(FieldKey("big") to "big-talk", coach.seen.last())
        field("Ask or make a change…").assertIsNotFocused()
        goBack()
        onNodeWithText("Ask Coach").assertIsDisplayed()

        coach.unseen = EndedAnswer(FieldKey("big"), conversation = null, hasAnswer = false)
        waitForIdle()
        tap("Coach couldn’t finish")
        assertEquals(FieldKey("big") to null, coach.seen.last())
        field("Ask or make a change…").assertIsDisplayed()
    }

    @Test
    fun `a step that an answer names opens over it, but only where the answer is about the open roadmap`() = inRoom {
        tap("Ask Coach")
        tapSymbol("History")
        tap("Big talk")
        onNodeWithText("Begin with Next task.").performFirstLinkClick()
        waitForIdle()
        onNodeWithText("Complete").assertIsDisplayed()
        goBack()
        onNodeWithText("Begin with Next task.").assertIsDisplayed()

        tapSymbol("History")
        tap("Small talk")
        val answer = onNodeWithText("Begin with Next task.").fetchSemanticsNode()
        assertEquals(false, answer.config[SemanticsProperties.Text].single().hasLinkAnnotations(0, 21))
    }

    @Test
    fun `what Coach wrote leads to its step as long as that is there, and in the open roadmap alone`() {
        val receipts = listOf(
            Receipt("big", "next", "Next task", Receipt.Change.Completed),
            Receipt("big", "gone", "Old task", Receipt.Change.Described, isThere = false),
            Receipt("small", "other", "Other task", Receipt.Change.Renamed),
        )
        val parts = receipts.mapIndexed(RoadmapPart::Wrote)
        coach.tell(ofBig.copy(messages = listOf(asked, answered("a1", "", "2030-01-31T10:00:10", parts = parts))))

        inRoom {
            tap("Ask Coach")
            tapSymbol("History")
            tap("Big talk")

            onNodeWithText("Description changed · Old task").assertIsDisplayed()
            onNodeWithText("Renamed · Other task").assertIsDisplayed()
            val leading = listOf("Marked done · Next task", "Description changed · Old task", "Renamed · Other task")
                .filter { onAllNodes(hasText(it) and hasClickAction()).fetchSemanticsNodes().isNotEmpty() }
            assertEquals(listOf("Marked done · Next task"), leading)

            tap("Marked done · Next task")
            onNodeWithText("Complete").assertIsDisplayed()
        }
    }

    @Test
    fun `the history begins with what was said about the open roadmap, and can show that of one alone`() = inRoom {
        tap("Ask Coach")
        tapSymbol("History")
        assertEquals(
            listOf(
                "Big talk | Big roadmap | Today",
                "Talk of a task | About Big task | Yesterday",
                "Other conversations",
                "Small talk | Small roadmap · 2 changes | Jan 29",
            ),
            history(),
        )

        tap("Every roadmap")
        tap("Small roadmap")
        assertEquals(listOf("Other conversations", "Small talk | Small roadmap · 2 changes | Jan 29"), history())
    }

    @Test
    fun `whoever deletes a conversation is told of the changes that go with it`() = inRoom {
        tap("Ask Coach")
        tapSymbol("History")
        onNodeWithText("Small talk").performTouchInput { longClick() }
        waitForIdle()
        tap("Delete conversation")

        onNodeWithText("Its 2 suggested changes go with it. You can’t undo this.").assertIsDisplayed()
    }

    @Test
    fun `the chat and the step over it are there again after Android has ended the app`() = inRoom { restoration ->
        tap("Ask Coach")
        tapSymbol("History")
        tap("Big talk")
        onNodeWithText("Begin with Next task.").performFirstLinkClick()
        waitForIdle()
        restoration.emulateSaveAndRestore()
        waitForIdle()

        onNodeWithText("Complete").assertIsDisplayed()
        goBack()
        onNodeWithText("Begin with Next task.").assertIsDisplayed()
        goBack()
        onNodeWithText("Ask Coach").assertIsDisplayed()
    }
}
