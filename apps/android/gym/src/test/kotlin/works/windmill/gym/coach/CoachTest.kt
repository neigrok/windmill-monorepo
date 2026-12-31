package works.windmill.gym.coach

import android.content.ClipboardManager
import android.content.ComponentName
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.activity.ComponentDialog
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasNoClickAction
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowDialog
import works.windmill.coach.AnswerReport
import works.windmill.coach.AwaitedAnswer
import works.windmill.coach.CoachCalls
import works.windmill.coach.ComesTo
import works.windmill.coach.ConversationRow
import works.windmill.coach.Message
import works.windmill.coach.Read
import works.windmill.coach.Standing
import works.windmill.coach.TalkFake
import works.windmill.coach.TalkWork
import works.windmill.coach.answered
import works.windmill.coach.field.pictureBytes
import works.windmill.coach.question
import works.windmill.coach.read
import works.windmill.coach.told
import works.windmill.design.over.ReportTrouble
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.waitFor

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class CoachTest {
    private val legs = Routine("legs", "Legs", listOf(PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }, restSeconds = 120)))
    private val program = ProgramFake(listOf(legs))
    private val rack = WorkoutFake(program)
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val programWork = ProgramWork(program, scope)
    private val workoutWork = WorkoutWork(rack, scope)

    private val bigTalk = TalkFake(
        "Big talk",
        listOf(
            question("q1", "Big question", "2030-06-15T10:00:00"),
            answer("a1", "# Big head\n\nBig answer", "2030-06-15T10:00:10", read = ReadLine.Workouts(count = 4, weeks = 2)),
            question("q2", "Small question", "2030-06-15T10:20:00"),
            answer("a2", "Small answer", "2030-06-15T10:20:10", made = listOf(Made.OfRoutine(legs)), read = ReadLine.Nothing),
        ),
        steps = mapOf(
            "a1" to listOf(
                GymStep(Ability.ListRoutines, StepDetail.Routines(listOf("Legs", "Arms"))),
                GymStep(Ability.ListNotes, StepDetail.Notes(2)),
                GymStep(Ability.ShareWorkout, StepDetail.Nothing),
                GymStep(Ability.EndWorkoutLink, StepDetail.Nothing),
            ),
        ),
    )
    private val bigRow = ConversationRow("big", "Big talk", bigTalk.window(3, 1).single().at, ComesTo.Made(CameTo.Routines(1)))
    private val smallRow = ConversationRow("small", "Small talk", bigTalk.window(0, 1).single().at, ComesTo.Answering)

    private var talks = TalksFake(listOf(bigRow, smallRow), mapOf("big" to bigTalk))
    private val work by lazy { TalkWork(talks, scope) }
    private val coachWork by lazy { CoachWork(talks, scope) }
    private var calls by mutableStateOf(CoachCalls())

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
                WindmillTheme(Palette.Gym) {
                    val workouts = Workouts(rack.open, workoutWork, rack.isRead)
                    GymRoom(menu = {}, Gym(program.program, programWork, workouts, coach = Coach(talks.talks, work, coachWork, calls)))
                }
            }
            waitForIdle()
            steps(restoration)
        }

    private fun inTalk(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) = inRoom {
        tap("Coach")
        tapSymbol("History")
        tap("Big talk")
        steps(it)
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onAllNodesWithContentDescription(says).onLast().performClick()
        waitForIdle()
    }

    // A sheet is a window of its own, and Back goes to the window in front.
    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        val over = ShadowDialog.getLatestDialog()?.takeIf { it.isShowing } as ComponentDialog?
        runOnUiThread { (over?.onBackPressedDispatcher ?: activity!!.onBackPressedDispatcher).onBackPressed() }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.assertShows(words: String) =
        onAllNodesWithText(words).onFirst().assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.assertGone(words: String) = onAllNodesWithText(words).assertCountEquals(0)

    private fun SemanticsNodeInteraction.act(words: String) {
        val acts = fetchSemanticsNode().config[SemanticsActions.CustomActions]
        assertEquals(true, acts.single { it.label == words }.action())
    }

    private fun AndroidComposeUiTest<ComponentActivity>.transcript() =
        onAllNodes(hasScrollToIndexAction()).onLast()

    // What TalkBack says of the conversation, part by part.
    private fun AndroidComposeUiTest<ComponentActivity>.spoken(): List<String> =
        transcript().fetchSemanticsNode().children.filterNot { it.boundsInRoot.isEmpty }.flatMap { part ->
            val nodes = generateSequence(listOf(part)) { level -> level.flatMap { it.children }.ifEmpty { null } }.flatten()
            nodes.mapNotNull { node ->
                val says = node.config.getOrNull(SemanticsProperties.ContentDescription)
                (says ?: node.config.getOrNull(SemanticsProperties.Text)?.map { it.text })?.joinToString(" ")
            }
        }

    @Test
    fun `a conversation is read from its top down, each question before its answer and an answer before what one does with it`() = inTalk {
        assertEquals(
            listOf(
                "Today 10:00 AM",
                "Big question",
                "Big head",
                "Big answer",
                "Copy answer",
                "Read 4 workouts · 2 weeks",
                "Small question",
                "Small answer",
                "Copy answer",
                "Read nothing from your log",
                "Legs Routine created · 1 movement",
            ),
            spoken(),
        )
    }

    // What was sent, from which field, and the conversation that it begins.
    private val sent = mutableListOf<String>()
    private fun sends() = CoachCalls(
        onSend = { field, _ ->
            sent += checkNotNull(talks.typed[field]).text
            "small"
        },
    )

    private fun AndroidComposeUiTest<ComponentActivity>.finishLegs() {
        tap("Legs")
        tap("Start")
        tap("Finish")
    }

    @Test
    fun `Coach on a receipt is asked about the workout at once, after its plan was saved if that was wanted`() {
        calls = sends()
        inRoom {
            finishLegs()
            tap("Save to Legs")
            rack.writes = false
            tap("Coach")
            mainClock.advanceTimeBy(500)
            assertShows("This routine could not be saved. Try again.")
            assertEquals(0 to emptyList<String>(), program.saves.size to sent)

            rack.writes = true
            tap("Coach")
            assertEquals(1 to listOf("Check my last workout."), program.saves.size to sent)
            onNodeWithContentDescription("History").assertIsDisplayed()
            assertGone("Well done.")
        }
    }

    @Test
    fun `what was typed for Coach before is not lost to a question that is brought, and nothing is sent`() {
        calls = sends()
        inRoom {
            tap("Coach")
            onNode(hasSetTextAction()).performTextInput("My own question")
            waitForIdle()
            tap("Routines")
            finishLegs()
            tap("Coach")

            onNode(hasSetTextAction()).assertTextEquals("Check my last workout.\nMy own question")
            assertEquals(emptyList<String>(), sent)
        }
    }

    @Test
    fun `whoever trains for the first time can have Coach build a routine from a program on paper`() {
        calls = sends()
        rack.open = Workout("workout 9", null, rack.time, null, rack.closesAt(rack.time), emptyList(), Place(null, isHidden = false))
        inRoom {
            tap("Add movement")
            assertGone("Build my routine")
            program.isLogRead = false
            runOnUiThread { runBlocking { program.delete("legs") } }
            waitForIdle()
            assertGone("Build my routine")
            program.isLogRead = true
            waitForIdle()
            onAllNodes(hasScrollToIndexAction()).onLast().performScrollToNode(hasText("Build my routine"))
            assertShows("Have a written program? Ask Coach to build it into a routine.")
            tap("Build my routine")

            onNode(hasSetTextAction()).assertIsFocused().assertTextEquals("Help me turn my written program into a routine.")
            assertEquals(emptyList<String>(), sent)
            onNodeWithContentDescription("Free workout, in progress", useUnmergedTree = true).assertIsDisplayed()

            onNode(hasContentDescription("Workout time", substring = true)).performClick()
            waitForIdle()
            assertShows("Choose your first movement")
        }
    }

    @Test
    fun `an old conversation opens where Coach's last answer begins, and a new one with the keyboard, which a drag lowers`() {
        val long = (1..40).joinToString("\n\n") { "Part $it" }
        talks.tell("big", question("q3", "Long question", "2030-06-15T12:00:00"))
        talks.tell("big", answer("a3", long, "2030-06-15T12:00:10"))

        inTalk {
            assertEquals("Part 1", spoken().first())
            onNodeWithContentDescription("Jump to latest").assertIsDisplayed()

            val field = onNode(hasSetTextAction())
            field.assertIsNotFocused().performClick()
            field.assertIsFocused()
            transcript().performTouchInput { swipeUp() }
            waitForIdle()
            field.assertIsNotFocused()

            tapSymbol("History")
            tapSymbol("New chat")
            onNode(hasSetTextAction()).assertIsFocused()

            tapSymbol("History")
            tap("Big talk")
            assertEquals("Part 1", spoken().first())
            talks.tell("big", answer("a3", "Half", "2030-06-15T12:00:10", Standing.Working(latest = null)))
            waitForIdle()
            onAllNodesWithContentDescription("Jump to latest").assertCountEquals(0)
        }
    }

    @Test
    fun `an answer that is written shows its latest step alone, and stays in sight as it grows`() = inTalk {
        val at = "2030-06-15T12:00:10"
        talks.tell("big", question("q3", "Long question", "2030-06-15T12:00:00"))
        talks.tell("big", answer("a3", "", at, Standing.Working(latest = null)))
        waitForIdle()
        onNodeWithContentDescription("Coach is thinking").assertIsDisplayed()

        talks.tell("big", answer("a3", "", at, Standing.Working(Ability.ListNotes)))
        waitForIdle()
        onNodeWithContentDescription("Read your notes").assertIsDisplayed()
        onAllNodesWithContentDescription("Coach is thinking").assertCountEquals(0)

        val long = (1..40).joinToString("\n\n") { "Part $it" }
        talks.tell("big", answer("a3", "$long\n\nPart 41 ", at, Standing.Working(Ability.ListNotes)))
        waitForIdle()
        assertShows("Part 40")
        onAllNodesWithContentDescription("Jump to latest").assertCountEquals(0)

        transcript().performTouchInput { swipeDown() }
        waitForIdle()
        val stood = onNodeWithText("Long question").getBoundsInRoot()
        talks.tell("big", answer("a3", "$long\n\nPart 41\n\nPart 42", at))
        waitForIdle()
        assertEquals(stood, onNodeWithText("Long question").getBoundsInRoot())

        tapSymbol("Jump to latest")
        assertShows("Part 42")
        onAllNodesWithContentDescription("Jump to latest").assertCountEquals(0)
    }

    @Test
    fun `an answer that grows is read again in its conversation alone, and the last words come with its end`() = inTalk {
        val at = "2030-06-15T12:00:10"
        fun grows(text: String, conversation: String?, textWrites: Int) {
            talks.grow("big", answer("a3", text, at, Standing.Working(latest = null)))
            calls = CoachCalls(awaited = AwaitedAnswer(conversation, isStopping = false, textWrites))
            waitForIdle()
        }
        talks.tell("big", answer("a3", "", at, Standing.Working(latest = null)))
        waitForIdle()
        talks.readings.clear()

        grows("Great.", conversation = "small", textWrites = 1)
        assertEquals(emptyList<String>(), talks.readings)
        grows("Great. Two.", conversation = null, textWrites = 1)
        assertShows("Great. Two.")
        grows("Great. Two days.", conversation = "big", textWrites = 2)
        assertShows("Great. Two days.")
        assertEquals(listOf("big", "big"), talks.readings)

        talks.tell("big", answer("a3", "Great. Two days. Rest.", at))
        calls = CoachCalls()
        waitForIdle()
        assertShows("Great. Two days. Rest.")

        talks.readings.clear()
        calls = CoachCalls(isSignedIn = true)
        waitForIdle()
        assertEquals(emptyList<String>(), talks.readings)
    }

    @Test
    fun `TalkBack is given an answer once, when it has ended, and none that had ended before`() {
        val manager = shadowOf(RuntimeEnvironment.getApplication().getSystemService(AccessibilityManager::class.java))
        manager.setEnabled(true)
        fun announced() = manager.sentAccessibilityEvents
            .filter { @Suppress("DEPRECATION") (it.eventType == AccessibilityEvent.TYPE_ANNOUNCEMENT) }
            .map { it.text.joinToString("") }

        inTalk {
            val at = "2030-06-15T12:00:10"
            for (text in listOf("", "# Big", "# Big plan\n\nTwo **days**")) {
                talks.tell("big", answer("a3", text, at, Standing.Working(latest = null)))
                waitForIdle()
            }
            assertEquals(emptyList<String>(), announced())

            talks.tell("big", answer("a3", "# Big plan\n\nTwo **days** a week", at, Standing.CutShort))
            waitForIdle()
            talks.tell("big", answer("a3", "# Big plan\n\nTwo **days** a week", at, Standing.CutShort, read = ReadLine.Nothing))
            waitForIdle()
            assertEquals(listOf("Big plan\nTwo days a week\nCut short. Ask Coach to go on."), announced())
        }
    }

    @Test
    fun `the end of an answer that did not go well is said under what arrived`() {
        val ends = mapOf(
            Standing.CutShort to "Cut short. Ask Coach to go on.",
            Standing.Declined to "Coach declined to answer this.",
            Standing.Failed to "Coach couldn’t finish. Ask again.",
            Standing.Stopped to "Stopped.",
            Standing.Interrupted to "Interrupted. What arrived is kept.",
            Standing.WorkingElsewhere to "Answering on another device",
        )
        inTalk {
            for ((standing, words) in ends) {
                talks.tell("big", answer("a2", "Small answer", "2030-06-15T10:20:10", standing))
                waitForIdle()
                assertEquals(standing.toString(), words, spoken().last { it != "Copy answer" })
            }
        }
    }

    @Test
    fun `an answer is copied as it was written, by its button and by TalkBack`() = inTalk {
        val clipboard = activity!!.getSystemService(ClipboardManager::class.java)
        fun copied() = clipboard.primaryClip?.getItemAt(0)?.text.toString()

        onAllNodesWithContentDescription("Copy answer").onFirst().performClick()
        waitForIdle()
        assertEquals("# Big head\n\nBig answer", copied())

        onNodeWithText("Big question").act("Copy question")
        waitForIdle()
        assertEquals("Big question", copied())
    }

    @Test
    fun `a held answer can be selected once it is whole, until Back leaves it as it was`() = inTalk {
        onNodeWithText("Big answer").performTouchInput { longClick() }
        waitForIdle()
        assertGone("Report answer")
        tap("Select text")
        onAllNodes(hasCustomAction("Select text")).assertCountEquals(1)

        goBack()
        assertShows("Small answer")
        onAllNodes(hasCustomAction("Select text")).assertCountEquals(3)

        talks.tell("big", answer("a2", "Small answer", "2030-06-15T10:20:10", Standing.Working(latest = null)))
        waitForIdle()
        onAllNodes(hasCustomAction("Select text")).assertCountEquals(2)
    }

    private fun hasCustomAction(words: String) = SemanticsMatcher("can $words") { node ->
        node.config.getOrNull(SemanticsActions.CustomActions).orEmpty().any { it.label == words }
    }

    @Test
    fun `what is selected in an answer stays so while one reads further`() {
        val long = (1..40).joinToString("\n\n") { "Part $it" }
        talks.tell("big", answer("a3", long, "2030-06-15T12:00:10"))

        inTalk {
            onNodeWithText("Part 9").performTouchInput { longClick() }
            tap("Select text")
            onNodeWithText("Part 9").performTouchInput { longClick() }
            val handles = onAllNodes(isPopup())
            handles.assertCountEquals(2)

            val stood = onNodeWithText("Part 9").getBoundsInRoot().top
            transcript().performTouchInput { swipeUp(startY = centerY, endY = centerY - 100.dp.toPx()) }
            waitForIdle()
            assertTrue(onNodeWithText("Part 9").getBoundsInRoot().top < stood)
            handles.assertCountEquals(2)
        }
    }

    @Test
    fun `an answer is reported with what its person adds, and the words stay until that came through`() = inTalk { restoration ->
        val reports = mutableListOf<AnswerReport>()
        val ends = Channel<ReportTrouble?>()
        fun end(trouble: ReportTrouble?) {
            runBlocking { ends.send(trouble) }
            waitForIdle()
        }
        fun openReport() {
            onNodeWithText("Big answer").performTouchInput { longClick() }
            waitForIdle()
            tap("Report answer")
        }
        calls = CoachCalls(onReport = { report ->
            reports += report
            ends.receive()
        })
        waitForIdle()

        openReport()
        assertShows("Windmill gets your question, this answer and what you write here.")
        onNode(hasSetTextAction() and hasText("What’s wrong? (optional)")).performTextInput("It adds up wrong.")
        tap("Send")
        onNodeWithText("Send").assertIsNotEnabled()
        end(ReportTrouble.NoConnection)
        onAllNodesWithText("Reporting needs a connection.").assertCountEquals(1)
        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertShows("It adds up wrong.")

        // Two taps so close that the button could not change between them.
        val send = onNodeWithText("Send").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        runOnUiThread { repeat(2) { send() } }
        waitForIdle()
        assertGone("Reporting needs a connection.")
        end(trouble = null)
        assertGone("Report this answer")
        assertShows("Thanks. Windmill got your report.")
        assertEquals(List(2) { AnswerReport("big", "a1", "It adds up wrong.") }, reports)

        openReport()
        assertGone("It adds up wrong.")
        val field = onNode(hasSetTextAction() and hasText("What’s wrong? (optional)"))
        field.performTextInput("Wrong. ".repeat(300))
        assertShows("Too long by 100 characters. The limit is 2,000.")
        onNodeWithText("Send").assertIsNotEnabled()
        field.performTextReplacement("Wrong. ".repeat(1_200))
        assertShows("Too long by 6,000 characters. The limit is 2,000.")
        field.performTextReplacement("Wrong. ".repeat(200))
        assertGone("Too long by 6,000 characters. The limit is 2,000.")
        tap("Send")
        tap("Cancel")
        end(ReportTrouble.NotTaken)
        assertGone("Report this answer")
        assertShows("Your report couldn’t be sent. Try again.")
    }

    @Test
    fun `what an answer rests on is told step by step`() = inTalk {
        tap("Read 4 workouts · 2 weeks")
        assertShows("What Coach read")
        assertShows("Read your program")
        assertShows("Legs · Arms")
        assertShows("Read your notes")
        assertShows("2 notes")
        assertShows("Shared a workout")
        assertShows("Ended a workout link")

        goBack()
        assertGone("What Coach read")
        assertShows("Small answer")
    }

    @Test
    fun `a photo fills the screen where this phone has it, and says so where it has not`() {
        talks.pictures["big-photo"] = pictureBytes()
        talks.tell("big", question("q3", "Long question", "2030-06-15T12:00:00", "big-photo", "other-photo"))

        inTalk {
            waitFor(hasContentDescription("Photo"))
            assertShows("Photo unavailable")

            tapSymbol("Photo")
            waitFor(hasContentDescription("Photo") and hasNoClickAction())
            assertGone("Long question")

            // It is as wide as the window, and what is nearer begins the further out of it.
            fun leftAfter(gesture: TouchInjectionScope.() -> Unit): Dp {
                val photo = onNodeWithContentDescription("Photo")
                photo.performTouchInput(gesture)
                waitForIdle()

                return photo.getUnclippedBoundsInRoot().left
            }
            val twice = leftAfter { doubleClick() }
            val back = leftAfter { doubleClick() }
            val pinched = leftAfter {
                pinch(center - Offset(20f, 0f), center - Offset(180f, 0f), center + Offset(20f, 0f), center + Offset(180f, 0f))
            }
            assertEquals(listOf((-206).dp, 0.dp, (-618).dp), listOf(twice, back, pinched))

            goBack()
            assertShows("Long question")
        }
    }

    @Test
    fun `a conversation is deleted after a question, except one that is being answered`() = inRoom {
        tap("Coach")
        tapSymbol("History")
        onNodeWithText("Small talk").assert(SemanticsMatcher.keyNotDefined(SemanticsActions.OnLongClick))

        onNodeWithText("Big talk").performTouchInput { swipeLeft() }
        waitForIdle()
        tap("Cancel")
        assertShows("Big talk")

        talks.deletes = false
        onNodeWithText("Big talk").performTouchInput { longClick() }
        waitForIdle()
        tap("Delete conversation")
        tap("Delete conversation")
        mainClock.advanceTimeBy(500)
        assertShows("This conversation could not be deleted. Try again.")
        assertShows("Big talk")

        talks.deletes = true
        onNodeWithText("Big talk").performTouchInput { swipeLeft() }
        waitForIdle()
        tap("Delete conversation")
        assertGone("Big talk")
    }

    @Test
    fun `a conversation that was deleted elsewhere gives way to a new one`() = inTalk {
        runBlocking { talks.delete("big") }
        waitForIdle()
        assertGone("Big answer")

        tapSymbol("History")
        assertGone("Big talk")
    }

    @Test
    fun `a conversation that has not arrived stays open until it is known to be gone`() = inTalk {
        val stillArriving = "Your full training history needs a connection to finish syncing."
        talks.isWhole = false
        runBlocking { talks.delete("big") }
        waitForIdle()
        assertShows(stillArriving)

        talks.isWhole = true
        waitForIdle()
        assertGone(stillArriving)
        assertShows("Coach")
    }

    @Test
    fun `under an answer stand its proposals, how many are gone, its routines, and then what else it made`() {
        val heavier = proposal("heavier")
        val goal = note("goal", "Big goal")
        val splitSquat = Movement("split-squat", "Split Squat", Equipment.Dumbbell)

        val kept = listOf(Made.OfNote(goal), Made.OfMovement(splitSquat), Made.OfRoutine(legs))
        val proposed = listOf(Made.GoneProposal, Made.OfProposal(heavier), Made.GoneProposal)

        assertEquals(
            listOf(
                GymPart.Proposed(heavier),
                GymPart.GoneProposals(2),
                GymPart.Routines(listOf(legs)),
                GymPart.SavedNote(goal),
                GymPart.MadeMovement(splitSquat),
            ),
            GymPart.all(kept + proposed),
        )
        assertEquals(listOf(GymPart.Routines(listOf(legs))), GymPart.all(kept.takeLast(1)))
    }

    @Test
    fun `where routines lie is said under the last answer of a conversation alone`() {
        val made = listOf(Made.OfRoutine(legs))
        val talk = OnThisPhone(
            TalkFake(
                "Big talk",
                listOf(
                    question("q1", "Big question", "2030-06-15T10:00:00"),
                    answer("a1", "Big answer", "2030-06-15T10:00:10", made = made),
                    question("q2", "Small question", "2030-06-15T10:20:00"),
                    answer("a2", "Small answer", "2030-06-15T10:20:10", made = made),
                ),
            ),
        )

        val saysWhere = listOf(0 to 2, 0 to 4).map { (first, size) ->
            talk.window(first, size).orEmpty().filter { it is Message.Answer && GymPart.OnlyHere in it.parts }.map { it.id }
        }
        assertEquals(listOf(emptyList(), listOf("a2")), saysWhere)
    }

    @Test
    fun `the conversation behind the list gives way to a new one as it is deleted there, and the list stays`() = inTalk { restoration ->
        tap("Read 4 workouts · 2 weeks")
        goBack()
        tapSymbol("History")
        onNodeWithText("Big talk").performTouchInput { swipeLeft() }
        waitForIdle()
        tap("Delete conversation")

        assertGone("Big talk")
        assertShows("Small talk")
        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertShows("Small talk")

        goBack()
        assertGone("Small talk")
        assertGone("Big answer")
        onNodeWithContentDescription("History").assertIsDisplayed()
    }

    @Test
    fun `a conversation that goes as the list is opening takes nothing of the list with it`() = inTalk {
        mainClock.autoAdvance = false
        onAllNodesWithContentDescription("History").onLast().performClick()
        mainClock.advanceTimeBy(48)
        runBlocking { talks.delete("big") }
        mainClock.advanceTimeBy(2_000)
        mainClock.autoAdvance = true
        waitForIdle()

        assertShows("Small talk")
    }

    @Test
    fun `what is open of a conversation closes as another phone deletes it`() {
        talks.pictures["big-photo"] = pictureBytes()
        talks.tell("big", question("q3", "Long question", "2030-06-15T12:00:00", "big-photo"))

        inTalk {
            tap("Read 4 workouts · 2 weeks")
            assertShows("What Coach read")
            runBlocking { talks.delete("big") }
            waitForIdle()
            assertGone("What Coach read")
        }

        talks = TalksFake(listOf(bigRow), mapOf("big" to bigTalk)).also { it.pictures["big-photo"] = pictureBytes() }
        talks.tell("big", question("q3", "Long question", "2030-06-15T12:00:00", "big-photo"))
        inTalk {
            waitFor(hasContentDescription("Photo"))
            tapSymbol("Photo")
            onNodeWithContentDescription("Back").assertIsDisplayed()
            runBlocking { talks.delete("big") }
            waitForIdle()
            onAllNodesWithContentDescription("Back").assertCountEquals(0)
            assertShows("Routines")
        }
    }

    @Test
    fun `a second deletion waits for the first, and each that fails says so`() = inRoom {
        tap("Coach")
        tapSymbol("History")
        runBlocking { talks.slowly.lock() }
        work.delete("big")
        work.delete("small")
        waitForIdle()
        assertShows("Big talk")

        talks.slowly.unlock()
        waitForIdle()
        assertGone("Big talk")
        assertGone("Small talk")
    }

    // How far from the page's side each column of the table begins.
    private fun AndroidComposeUiTest<ComponentActivity>.columns(vararg heads: String) =
        heads.map { onNodeWithText(it, useUnmergedTree = true).getBoundsInRoot().left }

    @Test
    fun `a table keeps its columns under each word of a row, and lays them out anew once the row is whole`() = inTalk {
        val at = "2030-06-15T12:00:10"
        fun grows(row: String) {
            talks.tell("big", answer("a3", "| Day | Lift | Load |\n|---|---|---|\n| Mon | Squat | 100 |\n$row", at, Standing.Working(latest = null)))
            waitForIdle()
        }

        grows("")
        val before = columns("Day", "Lift", "Load")
        for (row in listOf("| Thu ", "| Thu | Dumbbell ", "| Thu | Dumbbell bench press ", "| Thu | Dumbbell bench press | 30 |")) {
            grows(row)
            assertEquals(row, before, columns("Day", "Lift", "Load"))
        }

        grows("| Thu | Dumbbell bench press | 30 |\n")
        assertEquals(true, columns("Load").single() > before.last())
    }

    @Test
    fun `nobody says that nothing was asked before all of it is here`() {
        talks = TalksFake(isWhole = false)
        inRoom {
            tap("Coach")
            tapSymbol("History")
            assertGone("No conversations yet")
            assertShows("Your full training history needs a connection to finish syncing.")
        }
    }

    @Test
    fun `what could not be read is asked for once more`() {
        talks.reads = false
        inRoom {
            tap("Coach")
            tapSymbol("History")
            tap("Try again")
            assertShows("Big talk")
        }
    }

    @Test
    fun `over the workout Coach says which set waits, and what it made opens beside the workout`() {
        runBlocking { rack.start("legs") }
        inRoom {
            tapSymbol("Coach")
            assertShows("Set 1 · 100 × 5")
            tapSymbol("History")
            tap("Big talk")
            assertShows("Small answer")

            tap("Legs")
            onNodeWithContentDescription("Edit").assertIsDisplayed()
            assertGone("Small answer")
        }
    }

    @Test
    fun `the conversation and what lies over it are there again after the app was ended`() = inTalk { restoration ->
        tap("Read 4 workouts · 2 weeks")
        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertShows("What Coach read")

        goBack()
        assertGone("What Coach read")
        assertShows("Small answer")
    }
}
