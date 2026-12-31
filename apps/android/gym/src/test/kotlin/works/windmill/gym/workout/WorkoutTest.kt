package works.windmill.gym.workout

import android.content.ComponentName
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import java.time.Duration
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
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
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.GymWay
import works.windmill.gym.RefusedChange
import works.windmill.gym.RefusedSet
import works.windmill.gym.WhyRefused
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class WorkoutTest {
    private val squats = PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }, restSeconds = 120)
    private val legs = Routine("legs", "Legs", listOf(squats, PlanLine("leg-curl"), PlanLine("chin-up", List(2) { SetTarget(8) })))
    private val arms = Routine("arms", "Arms", listOf(PlanLine("dumbbell-press")))
    private val program = ProgramFake(listOf(legs, arms), lastSets = mapOf("leg-curl" to LastSet(40.0, 12, LastTrained.DaysAgo(8))))
    private val store = WorkoutFake(program)
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val programWork = ProgramWork(program, scope)
    private val work = WorkoutWork(store, scope)

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private var way by mutableStateOf<GymWay?>(null)
    private var isAsked by mutableStateOf(false)
    private var isOff by mutableStateOf(false)
    private var refused by mutableStateOf<RefusedChange?>(null)
    private val noticed = mutableListOf<String>()

    private fun notice() = WorkoutNotice(
        isAsked,
        isOff,
        onAsked = { noticed += "asked" },
        onShow = { noticed += "show" },
        onDecline = { noticed += "decline" },
    )

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                CompositionLocalProvider(LocalHapticFeedback provides Touches()) {
                    WindmillTheme(Palette.Gym) {
                        val gym = Gym(program.program, programWork, Workouts(store.open, work, store.isRead), refused = refused)
                        GymRoom(menu = {}, gym, notice(), way, onArrived = { way = null }, onWorkoutInFront = { isInFront = it })
                    }
                }
            }
            waitForIdle()
            steps(restoration)
        }

    private val felt = mutableListOf<HapticFeedbackType>()
    private var isInFront = false

    private inner class Touches : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt += hapticFeedbackType
        }
    }

    // From the foot of the routine's page.
    private fun inWorkout(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) = inRoom {
        tap("Legs")
        tap("Start")
        steps(it)
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onNodeWithText(words).performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onNode(startsWith(says)).performClick()
        waitForIdle()
    }

    @Test
    fun `a set that the account did not take is named in the workout and outside it`() {
        val lifted = RefusedSet("Back Squat", Lift(102.5, 5))
        refused = RefusedChange("1", WhyRefused.WorkoutFinished, lifted)
        inWorkout {
            onNodeWithText("Back Squat 102.5 × 5 not sent. This workout has already finished.").assertIsDisplayed()

            refused = RefusedChange("2", WhyRefused.Full(200), lifted)
            waitForIdle()
            onNodeWithText("Back Squat 102.5 × 5 not sent. Room for 200 sets — remove one.").assertIsDisplayed()

            refused = RefusedChange("3", WhyRefused.MovementGone, RefusedSet(null, Lift(60.0, 8)))
            waitForIdle()
            onNodeWithText("Movement 60 × 8 not sent. This movement is no longer available.").assertIsDisplayed()

            goBack()
            onNodeWithText("Movement 60 × 8 not sent. This movement is no longer available.").assertIsDisplayed()
        }
    }

    // The store hears where the person is once they have stood still for a moment.
    private fun AndroidComposeUiTest<ComponentActivity>.standStill() {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.type(label: String, words: String) {
        onNode(field(label)).performTextReplacement(words)
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.assertSays(words: String) {
        mainClock.advanceTimeBy(500)
        onNodeWithText(words).assertIsDisplayed()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.isLit(): Boolean {
        val views = generateSequence(listOf(activity!!.window.decorView)) { level ->
            level.filterIsInstance<android.view.ViewGroup>()
                .flatMap { group -> List(group.childCount, group::getChildAt) }
                .ifEmpty { null }
        }
        return views.flatten().any { it.keepScreenOn }
    }

    private fun field(label: String) = hasSetTextAction() and (hasText(label) or startsWith(label))

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    private val lifted get() = store.open?.movements.orEmpty().map { walked -> walked.logged.map { "${it.lift.loadKg} × ${it.lift.reps}" } }

    @Test
    fun `a routine is started and a set logged as it was changed on the rack`() = inWorkout {
        onNodeWithContentDescription("Set 1, current, 100 kilograms, 5 reps").assertIsDisplayed()
        tapSymbol("+2.5")
        tapSymbol("More reps")
        tapSymbol("Log set, 102.5 kilograms, 6 reps")

        assertEquals(listOf(listOf("102.5 × 6"), emptyList(), emptyList()), lifted)
        onNodeWithContentDescription("Set 1, logged, 102.5 kilograms, 6 reps").assertIsDisplayed()
        onNode(startsWith("Set 2, current")).assertIsDisplayed()
        assertEquals(listOf(HapticFeedbackType.SegmentTick, HapticFeedbackType.SegmentTick, HapticFeedbackType.Confirm), felt)
    }

    @Test
    fun `two quick taps log one set`() = inWorkout {
        store.held = CompletableDeferred()
        repeat(2) { tapSymbol("Log set") }
        store.held!!.complete(Unit)
        waitForIdle()

        assertEquals(listOf("100.0 × 5"), lifted.first())
        assertEquals(listOf(HapticFeedbackType.Confirm), felt)
        mainClock.advanceTimeBy(500)
        onNodeWithText("The workout changed. Check the current set.").assertDoesNotExist()
    }

    @Test
    fun `a set logged outside the app turns the page where the walk went on, and keeps what lies over it`() = inWorkout {
        standStill()
        tapSymbol("This workout")

        val squat = store.open!!.movements.first()
        val done = store.walked(squats, List(3) { LoggedSet("set $it", it + 1, Lift(100.0, 5)) }, squat.movement)
        store.open = store.open!!.copy(movements = listOf(done) + store.open!!.movements.drop(1), place = Place("leg-curl", isHidden = false))
        waitForIdle()

        onNodeWithText("Add movement").assertExists()
        onNode(hasStateDescription("2 of 3")).assertIsDisplayed()
        assertEquals(emptyList<HapticFeedbackType>(), felt)
    }

    @Test
    fun `a person is asked once for the notification, and one that was swiped away can be shown again`() = inWorkout {
        isAsked = true
        waitForIdle()
        onNodeWithText("Show this workout on the lock screen?").assertIsDisplayed()
        tap("Show")
        tapSymbol("Close")
        assertEquals(listOf("asked", "show", "decline"), noticed)

        isAsked = false
        isOff = true
        waitForIdle()
        onNodeWithText("Show this workout on the lock screen?").assertDoesNotExist()
        tapSymbol("This workout")
        onNodeWithText("Notification off").assertIsDisplayed()
        tap("Show")
        assertEquals("show", noticed.last())
    }

    @Test
    fun `a way from outside the app is followed once`() = inRoom {
        way = GymWay.Start("no-routine")
        waitForIdle()
        assertNull(store.open)

        way = GymWay.Start("legs")
        waitForIdle()
        onNode(startsWith("Set 1, current")).assertIsDisplayed()
        val workout = store.open!!.id

        // What asks for another workout is given the one that is under way, and starts none.
        goBack()
        way = GymWay.Start("arms")
        waitForIdle()
        onNode(startsWith("Set 1, current")).assertIsDisplayed()
        assertEquals(workout, store.open!!.id)

        goBack()
        way = GymWay.OpenWorkout("workout of yesterday")
        waitForIdle()
        onNodeWithContentDescription("New routine").assertIsDisplayed()
        way = GymWay.OpenWorkout(workout)
        waitForIdle()
        onNode(startsWith("Set 1, current")).assertIsDisplayed()

        goBack()
        onNodeWithText("The log").performClick()
        way = GymWay.Routines
        waitForIdle()
        onNodeWithContentDescription("New routine").assertIsDisplayed()
        assertNull(way)
    }

    @Test
    fun `what is typed on the rack outlives a hidden workout and the end of the app`() = inWorkout { restoration ->
        type("Load", "87.5")
        type("Reps", "3")
        goBack()
        onNodeWithContentDescription("New routine").assertIsDisplayed()

        restoration.emulateSaveAndRestore()
        tapSymbol("Workout time")
        onNode(startsWith("Log set, 87.5 kilograms, 3 reps")).assertIsDisplayed()
        standStill()
        assertEquals(NewSet("back-squat", 1, Lift(87.5, 3)), store.dialled)
        assertEquals(false, store.told.last().isHidden)
    }

    @Test
    fun `a field left empty is not logged, and gets back what it was offered`() = inWorkout {
        type("Load", "")
        tap("Log set")

        assertSays("Check the weight and reps before logging.")
        onNode(startsWith("Log set, 100 kilograms, 5 reps")).assertIsDisplayed()
        assertEquals(0, store.open!!.countOfSets)
    }

    @Test
    fun `a set that another one overtook is not logged, and the rack shows the one that waits`() = inWorkout {
        type("Load", "87.5")
        store.refuses = WorkoutRefusal.SetChanged
        tapSymbol("Log set")

        assertSays("The workout changed. Check the current set.")
        onNode(startsWith("Log set, 100 kilograms, 5 reps")).assertIsDisplayed()
    }

    @Test
    fun `the rest is counted from the last set, however long the app was away`() = inWorkout {
        store.time += Duration.ofMinutes(1)
        tapSymbol("Log set")
        store.time += Duration.ofSeconds(97)
        mainClock.advanceTimeBy(1_000)
        onNodeWithContentDescription("Since last set, 1 minute, 37 seconds, target 2 minutes").assertExists()

        store.time += Duration.ofMinutes(70)
        mainClock.advanceTimeBy(1_000)
        onNodeWithText("1:11:37", useUnmergedTree = true).assertExists()
        onNodeWithText("1:12:37", useUnmergedTree = true).assertExists()
    }

    @Test
    fun `the end of a rest is felt once`() = inWorkout {
        tapSymbol("Log set")
        mainClock.advanceTimeBy(119_000)
        assertEquals(0, felt.count { it == HapticFeedbackType.ContextClick })

        mainClock.advanceTimeBy(2_000)
        store.time += Duration.ofSeconds(121)
        goBack()
        tapSymbol("Workout time")
        mainClock.advanceTimeBy(121_000)
        assertEquals(1, felt.count { it == HapticFeedbackType.ContextClick })
    }

    @Test
    fun `the screen stays lit only while the workout is in front`() = inWorkout {
        assertEquals(true, isLit())
        tapSymbol("Set 1, current")
        assertEquals(true, isLit())
        repeat(2) { goBack() }
        assertEquals(false, isLit())
    }

    @Test
    fun `a second workout waits for the first`() = inWorkout {
        goBack()
        onNodeWithText("Arms").performTouchInput { longClick() }
        waitForIdle()
        tap("Start workout")

        assertSays("Finish the open workout first.")
        onNode(startsWith("Set 1, current, 100 kilograms")).assertIsDisplayed()
    }

    @Test
    fun `whoever starts a second workout twice in a row is led to the open one each time`() = inWorkout {
        repeat(2) {
            goBack()
            onNodeWithText("Arms").performTouchInput { longClick() }
            waitForIdle()
            tap("Start workout")
            onNode(startsWith("Set 1, current, 100 kilograms")).assertIsDisplayed()
        }
    }

    @Test
    fun `a workout is discarded only after the question`() = inWorkout {
        tapSymbol("Log set")
        tap("Legs")
        tap("Discard workout")
        onNodeWithText("This deletes the workout and its 1 set. You can’t undo this.").assertIsDisplayed()
        tap("Cancel")
        assertEquals(1, store.open!!.countOfSets)

        tap("Legs")
        tap("Discard workout")
        tap("Discard")
        assertNull(store.open)
        onNodeWithContentDescription("New routine").assertIsDisplayed()
    }

    @Test
    fun `a logged set is put right with a note, and one that was changed is not left without a question`() = inWorkout {
        tapSymbol("Log set")
        tapSymbol("Set 1, logged")
        onNode(field("Note")).performTextInput("Slow")
        waitForIdle()
        tapSymbol("Close")
        onNodeWithText("Discard changes?").assertIsDisplayed()
        tap("Keep editing")

        onNode(field("Load") and hasAnyAncestor(isDialog())).performTextReplacement("90")
        waitForIdle()
        tap("Save")
        val set = store.open!!.movements.first().logged.single()
        assertEquals(LoggedSet(set.id, 1, Lift(90.0, 5), "Slow"), set)
        onNodeWithText("Save").assertDoesNotExist()
        assertEquals(List(2) { HapticFeedbackType.Confirm }, felt)
    }

    @Test
    fun `a set's note is told on its row until it is cleared, and the set that waits stays whole in sight`() {
        RuntimeEnvironment.setQualifiers("en-w412dp-h640dp-mdpi")
        inWorkout {
            repeat(3) { tapSymbol("Log set") }
            for (number in 1..3) {
                tapSymbol("Set $number, logged")
                onNode(field("Note")).performTextInput("Felt heavy, so stay here one more week")
                waitForIdle()
                tap("Save")
            }
            val said = "Set 3, logged, 100 kilograms, 5 reps, Felt heavy, so stay here one more week"
            onNodeWithContentDescription(said).assertIsDisplayed()
            val waits = onNodeWithContentDescription("Set 4, current, open target")
            assertEquals(waits.getUnclippedBoundsInRoot(), waits.getBoundsInRoot())

            tapSymbol("Set 3, logged")
            tap("Clear note")
            onNodeWithText("Clear note").assertDoesNotExist()
            tap("Save")
            onNodeWithContentDescription("Set 3, logged, 100 kilograms, 5 reps").assertIsDisplayed()
        }
    }

    @Test
    fun `a tap on the sets first puts the keyboard away, and only then opens one`() = inWorkout {
        onNode(field("Load")).performClick()
        waitForIdle()
        tapSymbol("Set 1, current")
        onNode(field("Load")).assertIsNotFocused()
        onNodeWithText("Edit sets").assertDoesNotExist()

        tapSymbol("Set 1, current")
        onNodeWithText("Edit sets").assertIsDisplayed()
    }

    @Test
    fun `a tap at either side of the dots turns the page there, one on the clock does not, and TalkBack's swipe does`() = inWorkout {
        val dots = onNodeWithContentDescription("Movements")
        dots.performTouchInput { click(centerRight) }
        waitForIdle()
        dots.assert(hasStateDescription("2 of 3"))
        onNode(startsWith("Log set, 40 kilograms")).assertIsDisplayed()

        onNode(startsWith("Workout time")).performTouchInput { click(topCenter + Offset(0f, 4f)) }
        waitForIdle()
        dots.assert(hasStateDescription("2 of 3"))

        dots.performTouchInput { click(centerLeft) }
        waitForIdle()
        dots.assert(hasStateDescription("1 of 3"))
        dots.performTouchInput { click(centerLeft) }
        waitForIdle()
        dots.assert(hasStateDescription("1 of 3"))

        dots.performSemanticsAction(SemanticsActions.SetProgress) { it(0.5f) }
        waitForIdle()
        dots.assert(hasStateDescription("2 of 3"))
        assertEquals(List(3) { HapticFeedbackType.SegmentTick }, felt)
    }

    @Test
    fun `TalkBack says what a tap on a set opens, which movement is in front, and that a hidden workout goes on`() = inWorkout {
        fun opens(set: String) = onNode(startsWith(set)).fetchSemanticsNode().config[SemanticsActions.OnClick].label
        assertEquals("Edit sets", opens("Set 1, current"))
        tapSymbol("Log set")
        assertEquals("Fix set", opens("Set 1, logged"))

        tapSymbol("This workout")
        onNodeWithContentDescription("Back Squat, 1 of 3 sets").assertIsSelected()
        onNodeWithContentDescription("Leg Curl, 0 sets").assertIsNotSelected()

        repeat(2) { goBack() }
        onNodeWithContentDescription("Legs, in progress", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun `a note that is too long cannot be saved`() = inWorkout {
        tapSymbol("Log set")
        tapSymbol("Set 1, logged")
        onNode(field("Note")).performTextInput("ы".repeat(26))
        waitForIdle()

        onNodeWithText("This note is too long. Shorten it to save.", useUnmergedTree = true).assertExists()
        onNodeWithText("Save").assertIsNotEnabled()
    }

    @Test
    fun `a set is deleted only after the question`() = inWorkout {
        repeat(2) { tapSymbol("Log set") }
        tapSymbol("Set 1, logged")
        tap("Delete set")
        onNodeWithText("Delete set 1?").assertIsDisplayed()
        onAllNodesWithText("Delete set").onLast().performClick()
        waitForIdle()

        assertEquals(1, store.open!!.countOfSets)
        onNodeWithText("Delete set 1?").assertDoesNotExist()
        onNodeWithText("Delete set").assertDoesNotExist()
    }

    @Test
    fun `the sets of this workout change, and those of the routine do not`() = inWorkout { restoration ->
        tapSymbol("Set 2, planned")
        type("Load", "110")
        tap("Add set")
        onNode(startsWith("Set 1") or hasText("Set 1")).performTouchInput { swipeLeft() }
        waitForIdle()
        restoration.emulateSaveAndRestore()
        tap("Save")

        val changed = listOf(SetTarget(5, 110.0), SetTarget(5, 100.0), SetTarget(5, 100.0))
        assertEquals(changed, store.open!!.movements.first().plan.sets)
        assertEquals(squats, program.program.routines.first().lines.first())
        onNode(startsWith("Set 1, current, 110 kilograms")).assertIsDisplayed()
    }

    @Test
    fun `an open target shows the last lift, and its reps begin there`() = inWorkout {
        tapSymbol("This workout")
        tap("Leg Curl")
        tap("Leg Curl")
        tap("Edit sets")
        tap("Add set")
        onNodeWithText("40", useUnmergedTree = true).assertIsDisplayed()
        onNodeWithText("Max reps").assertIsDisplayed()

        tapSymbol("More reps")
        onNodeWithText("12 reps").assertIsDisplayed()
        tapSymbol("Fewer reps")
        tap("Save")
        assertEquals(listOf(SetTarget(reps = 11, loadKg = null)), store.open!!.movements[1].plan.sets)
    }

    @Test
    fun `a set logged outside the app is told in Edit sets at once, and what was changed there stays`() = inWorkout {
        tapSymbol("Set 1, current")
        tap("Add set")
        val squat = store.open!!.movements.first()
        val logged = store.walked(squats, listOf(LoggedSet("set 9", 1, Lift(100.0, 5))), squat.movement)
        store.open = store.open!!.copy(movements = listOf(logged) + store.open!!.movements.drop(1))
        waitForIdle()

        assertSays("Back Squat has a logged set now. Nothing changed.")
        onNodeWithContentDescription("Set 4").assertExists()
    }

    @Test
    fun `a movement leaves the workout from Edit sets only after the question`() = inWorkout {
        tapSymbol("Set 1, current")
        tap("Remove from workout")
        onNodeWithText("Remove Back Squat?").assertIsDisplayed()
        tap("Cancel")
        assertEquals(3, store.open!!.movements.size)

        tap("Remove from workout")
        tap("Remove movement")
        assertEquals(listOf("leg-curl", "chin-up"), store.open!!.movements.map { it.id })
        onNodeWithText("Edit sets").assertDoesNotExist()
    }

    @Test
    fun `a movement is swapped with the sets as they were just changed`() = inWorkout {
        tapSymbol("Set 1, current")
        tap("Add set")
        tap("Swap movement")
        onNodeWithText("Swap Back Squat").assertIsDisplayed()
        tap("Dumbbell Press")

        assertEquals(listOf("dumbbell-press", "leg-curl", "chin-up"), store.open!!.movements.map { it.id })
        assertEquals(4, store.open!!.movements.first().plan.sets.size)
        onNode(startsWith("Set 1, current")).assertIsDisplayed()
    }

    @Test
    fun `a movement of one's own is added, and is in front`() = inWorkout { restoration ->
        tap("Back Squat")
        tap("Add movement")
        onNode(hasSetTextAction()).performTextInput("Sled push")
        waitForIdle()
        tap("Create “Sled push”")
        restoration.emulateSaveAndRestore()
        tap("Add")

        assertEquals("Sled push", store.open!!.movements.last().movement.name)
        onNode(hasStateDescription("4 of 4")).assertIsDisplayed()
    }

    @Test
    fun `a movement that was begun in the picker is there again until the picker closes, and leaving it asks nothing`() = inWorkout { restoration ->
        fun search() {
            tap("Back Squat")
            tap("Add movement")
            onNode(hasSetTextAction()).performTextInput("Sled push")
            waitForIdle()
        }

        search()
        tap("Create “Sled push”")
        tap("Equipment")
        tap("Machine")
        goBack()
        restoration.emulateSaveAndRestore()
        tap("Create “Sled push”")
        onNodeWithText("Machine").assertIsDisplayed()

        repeat(2) { goBack() }
        search()
        tap("Create “Sled push”")
        onNodeWithText("Barbell").assertIsDisplayed()
    }

    @Test
    fun `movements are ordered and taken out in the list, except one with a logged set`() = inWorkout {
        tapSymbol("Log set")
        tapSymbol("This workout")
        onNodeWithContentDescription("Leg Curl, 0 sets").performCustomAccessibilityActionWithLabel("Move down")
        waitForIdle()
        assertEquals(listOf("back-squat", "chin-up", "leg-curl"), store.open!!.movements.map { it.id })

        onNodeWithContentDescription("Chin-up, 0 of 2 sets").performCustomAccessibilityActionWithLabel("Remove movement")
        waitForIdle()
        onAllNodesWithText("Remove movement").onLast().performClick()
        waitForIdle()
        assertEquals(listOf("back-squat", "leg-curl"), store.open!!.movements.map { it.id })

        onNodeWithContentDescription("Back Squat, 1 of 3 sets").performTouchInput { longClick() }
        waitForIdle()
        onNodeWithText("Remove movement").assertDoesNotExist()
    }

    @Test
    fun `a movement is dragged to its place, and the store is told once`() = inWorkout {
        tapSymbol("This workout")
        onNodeWithContentDescription("Back Squat, 0 of 3 sets").performTouchInput {
            down(Offset(right - 20f, centerY))
            repeat(16) { moveBy(Offset(0f, 5f)) }
        }
        waitForIdle()
        assertEquals("back-squat", store.open!!.movements.first().id)

        onNodeWithContentDescription("Back Squat, 0 of 3 sets").performTouchInput { up() }
        waitForIdle()
        assertEquals(listOf("leg-curl", "back-squat", "chin-up"), store.open!!.movements.map { it.id })
        assertEquals(listOf(HapticFeedbackType.SegmentTick), felt)
    }

    @Test
    fun `a movement whose new place was not written goes back to its old one, and its person is told`() = inWorkout {
        val names = listOf("Back Squat", "Leg Curl", "Chin-up")
        store.writes = false
        tapSymbol("This workout")
        onNodeWithContentDescription("Back Squat, 0 of 3 sets").performTouchInput {
            down(Offset(right - 20f, centerY))
            repeat(16) { moveBy(Offset(0f, 5f)) }
            up()
        }
        waitForIdle()

        onNodeWithText("Gym could not save this change. Try again.").assertIsDisplayed()
        assertEquals(names, names.sortedBy { onNode(startsWith("$it, 0")).fetchSemanticsNode().boundsInRoot.top })
    }

    @Test
    fun `a finished workout leaves its receipt, and its plan goes to the routine only if asked to`() = inWorkout { restoration ->
        repeat(4) { tapSymbol("Log set") }
        tap("Finish")
        restoration.emulateSaveAndRestore()
        onNodeWithText("Well done.").assertIsDisplayed()
        onNodeWithText("32 min · 4 sets · 2,000\u00A0kg").assertIsDisplayed()
        onNode(isToggleable()).assertIsOff()
        onNodeWithText("Coach").assertDoesNotExist()
        assertEquals(true, isInFront)
        assertEquals(List(5) { HapticFeedbackType.Confirm }, felt)
        tap("Done")
        assertEquals(false, isInFront)
        assertEquals(0, program.saves.size)
        onNodeWithContentDescription("New routine").assertIsDisplayed()

        // A new best on it is not felt beside the workout's end.
        store.receipt = store.receipt!!.copy(record = WorkoutFake.best)
        tap("Legs")
        tap("Start")
        tap("Finish")
        assertEquals(List(6) { HapticFeedbackType.Confirm }, felt)
        tap("Save to Legs")
        tap("Done")
        assertEquals(1, program.saves.size)
        assertEquals(List(7) { HapticFeedbackType.Confirm }, felt)
    }

    @Test
    fun `a routine that changed meanwhile is told in the place of the switch`() = inWorkout {
        tap("Finish")
        tap("Save to Legs")
        store.refuses = WorkoutRefusal.RoutineChanged
        tap("Done")

        onNodeWithText("Legs changed since you started.").assertIsDisplayed()
        onNode(isToggleable()).assertDoesNotExist()
        tap("Done")
        onNodeWithContentDescription("New routine").assertIsDisplayed()
    }

    @Test
    fun `a finish that was not written leaves the workout open`() = inWorkout {
        store.writes = false
        tap("Finish")

        assertSays("Gym could not save this change. Try again.")
        onNode(startsWith("Log set")).assertIsDisplayed()
    }

    @Test
    fun `a workout that ended on another device says so`() = inWorkout {
        store.open = null
        waitForIdle()
        onNodeWithText("This workout is no longer open").assertIsDisplayed()
        assertEquals(false, isLit())

        tapSymbol("Back")
        onNodeWithContentDescription("New routine").assertIsDisplayed()
    }

    @Test
    fun `what could not be read is read again`() {
        store.isRead = false
        inRoom {
            tap("Workout")
            onNodeWithText("Gym could not be read from this phone").assertIsDisplayed()
            onNodeWithText("Finish").assertDoesNotExist()
            store.open = Workout("workout 9", null, store.time, null, store.closesAt(store.time), listOf(store.walked(squats)), Place(null, isHidden = false))
            tap("Try again")

            onNodeWithText("Free workout").assertIsDisplayed()
            onNode(startsWith("Set 1, current")).assertIsDisplayed()
        }
    }

    @Test
    fun `an open workout is in front as the app starts, on the movement it was left at, unless it was hidden`() {
        store.open = Workout(
            "workout 9", "Legs", store.time, null, store.closesAt(store.time), legs.lines.map { store.walked(it) }, Place("chin-up", isHidden = false),
        )
        inRoom {
            onNode(hasStateDescription("3 of 3")).assertIsDisplayed()
            tapSymbol("Flip the sign")
        }

        store.open = store.open!!.copy(place = Place("chin-up", isHidden = true))
        inRoom { onNodeWithContentDescription("New routine").assertIsDisplayed() }
    }

    @Test
    fun `an open workout without a movement asks for the first`() {
        store.open = Workout("workout 9", null, store.time, null, store.closesAt(store.time), emptyList(), Place(null, isHidden = false))
        inRoom {
            onNodeWithText("Choose your first movement").assertIsDisplayed()
            tap("Add movement")
            tap("Back Squat")
            onNodeWithContentDescription("Set 1, current, open target").assertIsDisplayed()
        }
    }
}
