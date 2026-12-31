package works.windmill.gym.nottaken

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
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
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.log.LogEnd
import works.windmill.gym.log.LogFake
import works.windmill.gym.log.LogWork
import works.windmill.gym.log.Logs
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.sharing.sharesNothing
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.waitUntilSo

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class NotTakenTest {
    private val program = ProgramFake(emptyList())
    private val rack = WorkoutFake(program)
    private val log = LogFake(program)
    private val store = NotTakenFake(program)
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val programWork = ProgramWork(program, scope)
    private val workoutWork = WorkoutWork(rack, scope)
    private val logWork = LogWork(log, scope)
    private val sharing = sharesNothing(scope)
    private val work = NotTakenWork(store, scope)

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h1600dp-mdpi")
    }

    private fun inLog(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                WindmillTheme(Palette.Gym) {
                    val workouts = Workouts(rack.open, workoutWork, rack.isRead)
                    GymRoom(menu = {}, Gym(program.program, programWork, workouts, Logs(log.log, logWork, sharing), notTaken = store.notTaken(work)))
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

    private fun AndroidComposeUiTest<ComponentActivity>.tapSet(says: String) {
        onNode(startsWith(says)).performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    // The clock's hand is not turned here. Its numbers are typed, as on a phone that lies on its side.
    private fun AndroidComposeUiTest<ComponentActivity>.setClock(shown: String, hour: String, minute: String) {
        tap(shown)
        val fields = onAllNodes(hasSetTextAction())
        val count = fields.fetchSemanticsNodes().size
        fields[count - 2].performTextReplacement(hour)
        fields[count - 1].performTextReplacement(minute)
        tap("Use time")
    }

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    @Test
    fun `one workout that was not taken stands over the log, and with a second they have a page of their own`() {
        store.waiting = listOf(store.legs("legs", WhyNotTaken.Overlap, Remedy.Fix))

        inLog {
            onNodeWithText("Legs · Yesterday · 4 sets").assertIsDisplayed()
            onNodeWithText("Overlaps another workout — fix its times.").assertIsDisplayed()

            store.waiting += store.setsOfLegs("missed", WhyNotTaken.SetsMissed, Remedy.Retry)
            waitForIdle()
            onNodeWithText("2 need you").assertIsDisplayed()
            tap("2 workouts")
            onNodeWithText("Needs you").assertIsDisplayed()
            onNodeWithText("2 sets from Legs · Yesterday").assertIsDisplayed()

            store.waiting = emptyList()
            waitForIdle()
            onAllNodesWithText("Needs you").assertCountEquals(0)
            onNodeWithText("Lower B").assertIsDisplayed()
        }
    }

    @Test
    fun `each reason leads with its own way out, and one act goes at a time`() {
        val open = store.legs("1", WhyNotTaken.AccountWorkoutOpen, Remedy.KeepAsFinished, finishedAt = null)
        val sets = store.setsOfLegs("sets", WhyNotTaken.SetsMissed, Remedy.Retry)
        val cases = listOf(
            Triple(open, "Keep as finished", NotTakenAct.KeepAsFinished),
            Triple(store.legs("2", WhyNotTaken.Waits, Remedy.Retry), "Retry", NotTakenAct.Retry),
            Triple(sets.copy(id = "3"), "Retry", NotTakenAct.Retry),
            Triple(sets.copy(id = "4", why = WhyNotTaken.WorkoutDiscarded), "Retry", NotTakenAct.Retry),
            Triple(store.legs("5", WhyNotTaken.Other("big-code"), Remedy.Retry), "Retry", NotTakenAct.Retry),
        )

        inLog {
            for ((workout, button, _) in cases) {
                store.waiting = listOf(workout)
                store.gate = CompletableDeferred()
                waitForIdle()
                onNode(hasText("Yesterday", substring = true) and hasText("Legs", substring = true)).performClick()
                waitForIdle()

                tap(button)
                work.perform(workout.id, NotTakenAct.Discard)
                store.gate.complete(Unit)
                waitUntilSo("its answer was taken") { store.waiting.isEmpty() && work.underWay == null && work.answer == null }
                mainClock.advanceTimeBy(1_000)
                onNodeWithText("Fri, Oct 23").assertIsDisplayed()
            }
        }

        assertEquals(cases.map { (workout, _, act) -> workout.id to act }, store.asked)
    }

    @Test
    fun `the account's own code stands beside the day of a workout for which there are no other words`() {
        store.waiting = listOf(store.legs("legs", WhyNotTaken.Other("big-code"), Remedy.Fix))

        inLog {
            tap("Legs · Yesterday · 4 sets")
            onNodeWithText("Thu, Oct 22 · big-code").assertIsDisplayed()

            store.waiting = listOf(store.legs("legs", WhyNotTaken.Overlap, Remedy.Fix))
            waitForIdle()
            onNodeWithText("Thu, Oct 22").assertIsDisplayed()
        }
    }

    @Test
    fun `one that was added already can only be discarded, and one whose log is not whole yet waits`() {
        store.waiting = listOf(store.legs("legs", WhyNotTaken.ThereAlready, remedy = null))

        inLog {
            tap("Legs · Yesterday · 4 sets")
            onAllNodesWithText("Retry").assertCountEquals(0)
            tap("Discard workout")
            onNodeWithText("Discard this workout?").assertIsDisplayed()
            tap("Cancel")
            assertEquals(emptyList<Pair<String, NotTakenAct>>(), store.asked)

            store.waiting = listOf(store.legs("legs", WhyNotTaken.Overlap, remedy = null))
            waitForIdle()
            onNodeWithText("Your full training history needs a connection to finish syncing.").assertIsDisplayed()
            onAllNodesWithText("Discard workout").assertCountEquals(0)

            tapSymbol("More")
            tap("Discard workout")
            tap("Discard")
        }

        assertEquals(listOf("legs" to NotTakenAct.Discard), store.asked)
    }

    @Test
    fun `sets whose workout stays are asked about as sets, and stay when they could not be let go`() {
        store.waiting = listOf(store.setsOfLegs("missed", WhyNotTaken.SetsMissed, Remedy.Retry))
        store.end = LogEnd.NotWritten

        inLog {
            tap("2 sets from Legs · Yesterday")
            tapSymbol("More")
            tap("Discard 2 sets")
            onNodeWithText("Discard these sets?").assertIsDisplayed()
            onNodeWithText("This permanently removes the copy saved on this phone.").assertIsDisplayed()

            tap("Discard 2 sets")
            onNodeWithText("2 sets missed their workout — retry puts them back.").assertIsDisplayed()
            onNodeWithText("Retry").assertIsDisplayed()
        }

        assertEquals(listOf("missed" to NotTakenAct.Discard), store.asked)
    }

    @Test
    fun `times that overlap are moved with the whole workout, and the form outlives its process`() {
        store.waiting = listOf(store.legs("legs", WhyNotTaken.Overlap, Remedy.Fix))
        RuntimeEnvironment.setQualifiers("en-w1000dp-h470dp-land-mdpi")

        inLog { restoration ->
            tap("Legs · Yesterday · 4 sets")
            tap("Fix workout")
            onNodeWithText("Save and retry").assertIsNotEnabled()

            setClock("12:00 PM", "03", "00")
            restoration.emulateSaveAndRestore()
            onNodeWithText("Save and retry").assertIsEnabled()
            tap("Save and retry")
        }

        val (id, act) = store.asked.single()
        val draft = (act as NotTakenAct.Fix).draft
        assertEquals("legs", id)
        assertEquals(
            listOf(15 to 0, 15 to 5, 15 to 9, 15 to 30, 15 to 34, 15 to 45).map { (hour, minute) -> store.at(hour, minute).toEpochMilli() },
            listOf(draft.startedMs) + draft.sets.map { it.doneMs } + draft.finishedMs,
        )
    }

    @Test
    fun `at ordinary text size the clock has a dial, and the hour that is touched on it comes into the form`() {
        store.waiting = listOf(store.legs("legs", WhyNotTaken.Overlap, Remedy.Fix))

        inLog {
            tap("Legs · Yesterday · 4 sets")
            tap("Fix workout")
            tap("12:00 PM")
            onAllNodes(hasSetTextAction()).assertCountEquals(0)

            onNode(hasContentDescription("3 o'clock", substring = true) and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
            waitForIdle()
            tap("Use time")
            onNodeWithText("3:00 PM").assertIsDisplayed()
            tap("Save and retry")
        }

        val draft = (store.asked.single().second as NotTakenAct.Fix).draft
        assertEquals(store.at(15, 0).toEpochMilli(), draft.startedMs)
    }

    @Test
    fun `sets outside of their workout are told, before it by their own time and after it by its end`() {
        val movements = listOf(store.squats(14, 50), store.curls(15, 58))
        val outside = WhyNotTaken.Undated(setOf("back-squat 1 at 14", "back-squat 2 at 14"))
        val workout = store.legs("legs", outside, Remedy.Fix, movements, finishedAt = store.at(16, 0)).copy(startedAt = store.at(14, 52))
        store.waiting = listOf(workout)
        RuntimeEnvironment.setQualifiers("en-w1000dp-h470dp-land-mdpi")

        inLog {
            tap("Legs · Yesterday · 4 sets")
            tap("Fix workout")
            onNode(hasScrollToIndexAction()).performScrollToNode(startsWith("Set 2, logged, 45"))
            onNode(startsWith("Set 1, logged, 100 kilograms, 5 reps, 2:50 PM · outside the workout")).assertExists()
            onNode(startsWith("Set 2, logged, 45 kilograms, 8 reps, 4:02 PM · outside the workout")).assertExists()
            onNodeWithText("Save and retry").assertIsNotEnabled()

            tapSet("Set 1, logged, 100")
            setClock("2:50 PM", "02", "53")
            tap("Save")
            onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Finished"))
            setClock("4:00 PM", "04", "02")
            tap("Save and retry")
        }

        val draft = (store.asked.single().second as NotTakenAct.Fix).draft
        assertEquals(
            listOf(14 to 52, 14 to 53, 14 to 54, 15 to 58, 16 to 2, 16 to 2).map { (hour, minute) -> store.at(hour, minute).toEpochMilli() },
            listOf(draft.startedMs) + draft.sets.map { it.doneMs } + draft.finishedMs,
        )
    }

    @Test
    fun `the sets of a missing movement become another one's, or one of them is deleted, and Back asks before all that is lost`() {
        val movements = listOf(store.curls(12, 30), store.missing(12, 40))
        store.waiting = listOf(store.setsOfLegs("missed", WhyNotTaken.MovementGone, Remedy.Fix, movements))

        inLog {
            tap("3 sets from Legs · Yesterday")
            tap("Fix workout")
            onNodeWithText("Missing movement").assertIsDisplayed()
            tap("Swap movement")
            tap("Dumbbell Press")
            onAllNodesWithText("Missing movement").assertCountEquals(0)

            tapSet("Set 2, logged, 45")
            tap("Delete set")
            tap("Delete set")

            goBack()
            onNodeWithText("Discard changes?").assertIsDisplayed()
            goBack()
            tap("Save and retry")
        }

        val draft = (store.asked.single().second as NotTakenAct.Fix).draft
        assertEquals(
            listOf(Triple("leg-curl 1 at 12", "leg-curl", Lift(40.0, 10)), Triple("gone 1 at 12", "dumbbell-press", Lift(50.0, 10))),
            draft.sets.map { Triple(it.id, it.movement, it.lift) },
        )
    }
}
