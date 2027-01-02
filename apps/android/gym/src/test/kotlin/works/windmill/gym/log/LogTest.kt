package works.windmill.gym.log

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import java.time.Instant
import java.time.LocalDate
import java.util.Locale
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking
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
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.GymWay
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.sharing.sharesNothing
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class LogTest {
    private val program = ProgramFake(emptyList())
    private val rack = WorkoutFake(program)
    private var store = LogFake(program)
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val programWork = ProgramWork(program, scope)
    private val workoutWork = WorkoutWork(rack, scope)
    private val work by lazy { LogWork(store, scope) }
    private val sharing = sharesNothing(scope)
    private val felt = mutableListOf<HapticFeedbackType>()
    private var way by mutableStateOf<GymWay?>(null)

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private inner class Touches : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt += hapticFeedbackType
        }
    }

    private fun inLog(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                CompositionLocalProvider(LocalHapticFeedback provides Touches()) {
                    WindmillTheme(Palette.Gym) {
                        val workouts = Workouts(rack.open, workoutWork, rack.isRead)
                        val gym = Gym(program.program, programWork, workouts, Logs(store.log, work, sharing))
                        GymRoom(menu = {}, gym, way = way, onArrived = { way = null })
                    }
                }
            }
            tap("The log")
            steps(restoration)
        }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onNodeWithContentDescription(says).performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.hold(words: String) {
        onNodeWithText(words).performTouchInput { longClick() }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.type(words: String) {
        onNode(hasSetTextAction()).performTextReplacement(words)
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.assertSays(words: String) {
        mainClock.advanceTimeBy(500)
        onNodeWithText(words).assertIsDisplayed()
    }

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    private suspend fun history() = checkNotNull(store.log.read())

    private fun weighed(day: LocalDate) = runBlocking { history().weighed(day)?.kg }

    @Test
    fun `a full month stands between the cards of its day, under one head`() {
        val day = LocalDate.of(2026, 10, 1)
        val past = PastWorkout("big", "Big day", day, Instant.EPOCH, Instant.EPOCH, 60, 3)
        val rows = listOf(
            LogRow.Trained(past, isBest = false),
            LogRow.Best(program.squat, "big", 100.0),
            LogRow.FullMonth(day.minusMonths(1)),
            LogRow.Weighed(DayWeight(day, 80.0, at = null)),
        )

        val items = LogPage(listOf(LogDay(day, rows)), hasOlder = false, countOfWorkouts = 1).items

        assertEquals(
            listOf("2026-10-01", "workout big", "best back-squat big", "month 2026-09-01", "weight 2026-10-01", "end"),
            items.map { it.key },
        )
    }

    @Test
    fun `a typed weight is read with the language's mark, and what is wrong with it is told`() {
        val limits = WeightLimits(leastKg = 20, mostKg = 400, decimals = 2)
        val typed = listOf("82,4", "20", "400", "82,456", ",", "", "8,2,4", "19,99", "400,01")

        val read = typed.map { TypedWeight.read(it, ',', limits) }

        val expected = listOf(
            TypedWeight.Kg(82.4),
            TypedWeight.Kg(20.0),
            TypedWeight.Kg(400.0),
            TypedWeight.Kg(82.46),
            TypedWeight.Fault.NotANumber,
            TypedWeight.Fault.NotANumber,
            TypedWeight.Fault.TwoMarks,
            TypedWeight.Fault.OutOfRange,
            TypedWeight.Fault.OutOfRange,
        )
        assertEquals(expected, read)
    }

    @Test
    fun `a record opens on the window that shows the workout it was opened for, until another is chosen`() {
        val estimate = EstimatedSet("recent", Estimate(LocalDate.of(2026, 10, 1), Lift(100.0, 5), 116.7), isBest = false)
        val recent = MovementRecord(headline = null, Strength(1, listOf(estimate), chart = null, untoldBest = null), rows = emptyList())
        val opened = listOf(
            OpenRecord("squat"),
            OpenRecord("squat", marked = "recent"),
            OpenRecord("squat", marked = "long ago"),
            OpenRecord("squat", marked = "long ago", window = ChartWindow.Recent),
        )

        val windows = opened.map { it.shownWindow(recent) }

        assertEquals(listOf(ChartWindow.Recent, ChartWindow.Recent, ChartWindow.All, ChartWindow.Recent), windows)
    }

    @Test
    fun `asked for from outside, the routines close what lies over the log, and leave a weight that is half typed`() = inLog {
        tap("Lower B")
        way = GymWay.Routines
        waitForIdle()
        onNodeWithContentDescription("New routine").assertIsDisplayed()

        tap("The log")
        tapSymbol("Weigh in")
        type("82.4")
        way = GymWay.Routines
        waitForIdle()
        onNode(hasSetTextAction() and hasText("82.4")).assertIsDisplayed()

        tap("Save")
        onNodeWithContentDescription("New routine").assertIsDisplayed()
        assertEquals(82.4, weighed(store.today))
    }

    @Test
    fun `older workouts come as the list nears its end, which counts them all`() = inLog {
        onNode(hasScrollToIndexAction()).performScrollToNode(hasText("45 workouts"))

        assertSays("45 workouts")
        onNodeWithContentDescription("Weigh in").assertIsDisplayed()
    }

    @Test
    fun `Done on a receipt leads to its workout in the log, which nobody calls gone while the log is being read`() = inLog {
        runOnUiThread { runBlocking { store.discard("legs") } }
        rack.open = Workout("legs", null, rack.time, null, rack.closesAt(rack.time), listOf(rack.walked(PlanLine("back-squat"))), Place(null, isHidden = true))
        waitForIdle()
        onNode(startsWith("Workout time")).performClick()
        waitForIdle()
        tap("Finish")
        store.finish()
        store.held = CompletableDeferred()
        tap("Done")
        onNodeWithText("This workout is no longer here").assertDoesNotExist()

        store.held!!.complete(Unit)
        waitForIdle()
        onNodeWithText("Lower B").assertIsDisplayed()
        onNode(startsWith("Set 1, logged, 100")).assertIsDisplayed()

        goBack()
        onNodeWithContentDescription("Weigh in").assertIsDisplayed()
    }

    @Test
    fun `a set is put right, and another deleted, in a workout that is over`() = inLog {
        tap("Lower B")
        onNode(startsWith("Set 2, logged, 105")).performClick()
        waitForIdle()
        onNode(hasSetTextAction() and startsWith("Load")).performTextReplacement("102.5")
        waitForIdle()
        tap("Save")
        onNode(startsWith("Set 2, logged, 102.5")).assertIsDisplayed()
        assertEquals(listOf(HapticFeedbackType.Confirm), felt)

        onNode(startsWith("Set 4, logged, 100")).performTouchInput { swipeLeft() }
        waitForIdle()
        assertSays("Back Squat, 100 × 3. You can’t undo this.")
        tap("Cancel")
        onNode(startsWith("Set 4, logged, 100")).assertIsDisplayed().performTouchInput { longClick() }
        waitForIdle()
        tap("Delete set")
        tap("Delete set")
        onNode(startsWith("Set 4, logged, 100")).assertDoesNotExist()
        goBack()
        onNodeWithText("8 sets · 56m", substring = true).assertExists()
    }

    @Test
    fun `a workout is discarded once that is confirmed, and its page closes`() = inLog {
        tap("Lower B")
        tapSymbol("More")
        tap("Discard workout")
        assertSays("This deletes the workout and its 9 sets. You can’t undo this.")
        tap("Discard")

        onNodeWithContentDescription("Weigh in").assertIsDisplayed()
        onNodeWithText("Lower B").assertDoesNotExist()
    }

    @Test
    fun `a weigh-in is made for a day, put right and deleted`() = inLog {
        val before = store.today.minusDays(1)
        tapSymbol("Weigh in")
        onNodeWithText("Save").assertIsNotEnabled()
        type("8")
        onNode(hasSetTextAction()).performImeAction()
        assertSays("Between 20 and 500\u00A0kg")
        type("81.75")
        onNodeWithText("Between 20 and 500\u00A0kg").assertDoesNotExist()
        tap("Date")
        onNode(hasText("October 22, 2026", substring = true)).performClick()
        tap("Use date")
        tap("Save")
        assertEquals(81.75, weighed(before))

        tap("81.75\u00A0kg")
        onNodeWithText("Save").assertIsNotEnabled()
        type("81.5")
        onNodeWithText("Save").assertIsEnabled()
        tap("Save")
        assertEquals(81.5, weighed(before))
        assertEquals(List(2) { HapticFeedbackType.Confirm }, felt)

        hold("81.5\u00A0kg")
        tap("Delete weigh-in")
        assertSays("81.5\u00A0kg, Thu, Oct 22. You can’t undo this.")
        tap("Delete weigh-in")
        assertEquals(null, weighed(before))
    }

    @Test
    fun `a typed weight is not lost to a tap on Back, nor to the end of the app`() = inLog { restoration ->
        tapSymbol("Weigh in")
        type("81.5")
        goBack()
        assertSays("Discard changes?")
        tap("Keep editing")

        restoration.emulateSaveAndRestore()
        onNode(hasSetTextAction()).assertExists()
        tap("Save")
        assertEquals(81.5, weighed(store.today))
    }

    @Test
    fun `what could not be written is said, and what was typed stays`() = inLog {
        store.writes = false
        tapSymbol("Weigh in")
        type("81.5")
        tap("Save")
        assertSays("That weigh-in could not be saved. Try again.")
        onNode(hasSetTextAction()).assertExists()

        store.writes = true
        tap("Save")
        assertEquals(81.5, weighed(store.today))
    }

    @Test
    fun `a set that changed elsewhere is said, and its sheet closes`() = inLog {
        tap("Lower B")
        onNode(startsWith("Set 2, logged, 105")).performClick()
        waitForIdle()
        onNode(hasSetTextAction() and startsWith("Load")).performTextReplacement("102.5")
        store.refuses = WorkoutRefusal.SetChanged
        waitForIdle()
        tap("Save")

        onNode(hasSetTextAction() and startsWith("Load")).assertDoesNotExist()
        onNode(startsWith("Set 2, logged, 105")).assertIsDisplayed()
    }

    @Test
    fun `a finger held on the chart reads the dot that is nearest, and lets go of it after a while`() = inLog {
        tap("New best · Back Squat")
        val chart = onNodeWithContentDescription("Estimated strength chart")
        assertEquals("129.5 kg est · Today · 111 × 5", chart.fetchSemanticsNode().config[SemanticsProperties.StateDescription].replace('\u00A0', ' '))

        mainClock.autoAdvance = false
        chart.performTouchInput {
            down(Offset(width - 10f, 80f))
            advanceEventTime(800)
            moveTo(Offset(width - 11f, 80f))
        }
        mainClock.advanceTimeBy(800)
        chart.performTouchInput { moveTo(Offset(50f, 80f)) }
        mainClock.advanceTimeByFrame()
        mainClock.advanceTimeByFrame()
        onNodeWithText("12 workouts").assertDoesNotExist()
        assertEquals("116.7 kg est · Aug 7 · 100 × 5", chart.fetchSemanticsNode().config[SemanticsProperties.StateDescription].replace('\u00A0', ' '))
        assertEquals(2, felt.count { it == HapticFeedbackType.SegmentTick })

        chart.performTouchInput { up() }
        mainClock.advanceTimeBy(1_000)
        onNodeWithText("12 workouts").assertDoesNotExist()
        mainClock.advanceTimeBy(1_000)
        onNodeWithText("12 workouts").assertExists()
    }

    @Test
    fun `a chart too long for the phone opens at its newest end, also when the window before it was short`() =
        runAndroidComposeUiTest<ComponentActivity> {
            fun chart(count: Int): Chart {
                val first = LocalDate.of(2026, 1, 1)
                val dots = List(count) { ChartDot(first.plusDays(it.toLong()), it / (count - 1f), 80.0) }
                return Chart(dots, months = emptyList(), gaps = emptyList(), lowKg = 79.0, middleKg = 80.0, highKg = 81.0)
            }
            var shown by mutableStateOf(chart(5))
            setContent {
                WindmillTheme(Palette.Gym) {
                    val words = ChartWords("Big chart", shown.dots.map { "${it.day}" }, "Earlier", "Later", "Recent", "All of it")
                    val numbers = remember { Numbers(Locale.ENGLISH, decimals = 2) }
                    DatedChart(shown, words, ChartWindow.All, {}, numbers, logDates(store.today)) { from, to -> "$from – $to" }
                }
            }

            shown = chart(100)
            waitForIdle()

            val scrolled = onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.HorizontalScrollAxisRange))
            val range = scrolled.fetchSemanticsNode().config[SemanticsProperties.HorizontalScrollAxisRange]
            assertEquals(range.maxValue(), range.value())
            assertTrue(range.value() > 0)
        }

    @Test
    fun `a log with nothing in it is called empty only once all of it is here`() {
        store = LogFake(program, isEmpty = true, isWhole = false)
        inLog { restoration ->
            assertSays("Your full training history needs a connection to finish syncing.")
            onNodeWithText("No workouts yet").assertDoesNotExist()

            // It stands until it is closed, and is not told again on the way back, nor as the phone is turned.
            mainClock.advanceTimeBy(60_000)
            tapSymbol("Dismiss")
            goBack()
            tap("The log")
            restoration.emulateSaveAndRestore()
            mainClock.advanceTimeBy(500)
            onNodeWithText("Your full training history needs a connection to finish syncing.").assertDoesNotExist()

            store.complete()
            assertSays("No workouts yet")
            onNodeWithText("Your full training history needs a connection to finish syncing.").assertDoesNotExist()
        }
    }

    @Test
    fun `a workout that is not on the account yet says so in the list and on its page, and no other does`() {
        store = LogFake(program, unsent = setOf("legs", "closed"))
        inLog {
            onAllNodes(hasContentDescription("On this phone")).assertCountEquals(2)
            onNode(hasText("Lower B")).assert(hasContentDescription("On this phone"))

            tap("Lower B")
            assertSays("On this phone, not yet on your account.")
            goBack()
            tap("Free workout")
            assertSays("On this phone, not yet on your account.")
            goBack()
            onNode(hasText("Upper A") and hasContentDescription("New best")).performClick()
            waitForIdle()
            onNodeWithText("On this phone, not yet on your account.").assertDoesNotExist()
        }
    }

    @Test
    fun `nobody is told how much there is, or what was the best, before all of the log is here`() {
        store = LogFake(program, isWhole = false)
        inLog {
            assertSays("Your full training history needs a connection to finish syncing.")
            hold("82.4\u00A0kg")
            tap("Bodyweight")
            assertSays("Your full training history needs a connection to finish syncing.")
            goBack()

            tap("Lower B")
            tap("Back Squat")
            assertSays("Still syncing")
            onNodeWithText("Your full training record needs a connection to finish syncing.").assertIsDisplayed()
            goBack()
            goBack()

            store.complete()
            onNode(hasScrollToIndexAction()).performScrollToNode(hasText("45 workouts"))
            assertSays("45 workouts")
        }
    }

    @Test
    fun `no weigh-in is said to be missing before all of the log is here`() = runAndroidComposeUiTest<ComponentActivity> {
        val today = LocalDate.of(2026, 10, 23)
        val latest = DayWeight(today, 82.4, at = null)
        val dots = listOf(ChartDot(today.minusDays(60), 0f, 84.0), ChartDot(today, 1f, 82.4))
        val gap = ChartGap(today.minusDays(60), today)
        val chart = Chart(dots, months = emptyList(), listOf(gap), lowKg = 82.0, middleKg = 83.0, highKg = 84.0)
        var shown by mutableStateOf(Bodyweight(latest = null, earlier = emptyList(), chart = null))
        var isWhole by mutableStateOf(false)
        setContent {
            WindmillTheme(Palette.Gym) {
                val acts = BodyweightActs(onWindow = {}, onCorrect = {}, onDelete = {}, onBack = {})
                BodyweightPage(shown, ChartWindow.Recent, today, isWhole, Numbers(Locale.ENGLISH, decimals = 2), acts, snackbar = {})
            }
        }
        val sentences = listOf(
            "Your full training history needs a connection to finish syncing.",
            "No weigh-ins yet",
            "no weigh-in in the last 90 days",
            "no weigh-in · ",
        )
        fun told(whole: Boolean, bodyweight: Bodyweight): List<String> {
            isWhole = whole
            shown = bodyweight
            waitForIdle()
            return sentences.filter { onAllNodesWithText(it, substring = true).fetchSemanticsNodes().isNotEmpty() }
        }

        val pages = listOf(shown, Bodyweight(latest, emptyList(), chart = null), Bodyweight(latest, emptyList(), chart))
        assertEquals(List(3) { listOf(sentences[0]) }, pages.map { told(whole = false, it) })
        assertEquals(sentences.drop(1).map(::listOf), pages.map { told(whole = true, it) })
    }

    @Test
    fun `a movement is renamed from its record`() = inLog {
        tap("Lower B")
        tap("Back Squat")
        tapSymbol("Edit movement")
        type("Big squat")
        tap("Save")

        onNodeWithText("Big squat").assertIsDisplayed()
        goBack()
        onNodeWithText("Big squat").assertIsDisplayed()
        goBack()
        onNodeWithText("New best · Big squat").assertExists()
    }

    @Test
    fun `a workout that went elsewhere while its page is open is said to be gone`() = inLog { restoration ->
        tap("Lower B")
        runBlocking { store.discard("legs") }
        waitForIdle()
        assertSays("This workout is no longer here")

        store.lose()
        restoration.emulateSaveAndRestore()
        assertSays("Workout unavailable")
        tap("Try again")
        assertSays("This workout is no longer here")
    }
}
