package works.windmill.gym

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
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
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import java.time.LocalDate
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
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.Training

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class GymRoomTest {
    private val squats = PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }, restSeconds = 120)
    private val legs = Routine("legs", "Legs", listOf(squats, PlanLine("leg-curl"), PlanLine("chin-up")))
    private val arms = Routine("arms", "Arms", listOf(PlanLine("dumbbell-press")))
    private var store = ProgramFake(listOf(legs, arms))
    private val work by lazy { ProgramWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }
    private var isRead by mutableStateOf(true)

    // What the account did not take, the newest first.
    private val refused = mutableStateListOf<RefusedChange>()
    private var closes = true

    private fun close(): Boolean {
        if (closes) refused.removeAt(0)

        return closes
    }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private val felt = mutableListOf<HapticFeedbackType>()

    private inner class Touches : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt += hapticFeedbackType
        }
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent {
                CompositionLocalProvider(LocalHapticFeedback provides Touches()) {
                    WindmillTheme(Palette.Gym) {
                        val gym = Gym(store.program, work, refused = refused.firstOrNull(), closeRefused = ::close)
                        GymRoom(menu = {}, gym.takeIf { isRead })
                    }
                }
            }
            waitForIdle()
            steps(restoration)
        }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onNodeWithText(words).performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onNodeWithContentDescription(says).performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.editLegs() {
        tap("Legs")
        tapSymbol("Edit")
    }

    private fun field(label: String) = hasSetTextAction() and (hasText(label) or hasContentDescription(label))

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    @Test
    fun `a person who went to the log before the program was read stays there`() {
        isRead = false
        inRoom {
            tap("The log")
            isRead = true
            waitForIdle()
            onAllNodesWithText("The log").assertCountEquals(2)

            goBack()
            onNodeWithText("Legs").assertIsDisplayed()
        }
    }

    @Test
    fun `what the account did not take is told on every page until each is closed, where no routine is left too`() {
        store = ProgramFake(emptyList())
        refused += listOf(RefusedChange("3", WhyRefused.Gone), RefusedChange("2", WhyRefused.Gone), RefusedChange("1", WhyRefused.Full(100)))
        inRoom {
            mainClock.advanceTimeBy(60_000)
            onNodeWithText("This is no longer available.").assertIsDisplayed()
            tap("The log")
            onNodeWithText("This is no longer available.").assertIsDisplayed()
            goBack()
            tapSymbol("New routine")
            onNodeWithText("This is no longer available.").assertIsDisplayed()

            tapSymbol("Dismiss")
            assertEquals(listOf("2", "1"), refused.map { it.id })
            onNodeWithText("This is no longer available.").assertIsDisplayed()

            tapSymbol("Dismiss")
            onNodeWithText("There is room for 100. Remove one before adding another.").assertIsDisplayed()

            tapSymbol("Dismiss")
            assertEquals(emptyList<RefusedChange>(), refused.toList())
            onAllNodesWithContentDescription("Dismiss").assertCountEquals(0)
        }
    }

    @Test
    fun `every reason has its words`() {
        val reasons = mapOf(
            WhyRefused.ChangedElsewhere to "This changed elsewhere. Review the latest version.",
            WhyRefused.Gone to "This is no longer available.",
            WhyRefused.ThereAlready to "This change already exists.",
            WhyRefused.Full(100) to "There is room for 100. Remove one before adding another.",
            WhyRefused.WeighInAhead to "Choose today or an earlier day.",
            WhyRefused.WorkoutFinished to "This workout has already finished.",
            WhyRefused.WorkoutOpen to "Finish the open workout first.",
            WhyRefused.WorkoutOverlap to "This workout overlaps another workout.",
            WhyRefused.WorkoutChanged to "This workout changed elsewhere. Review the latest version.",
            WhyRefused.WorkoutUndated to "Check the workout’s start and finish times.",
            WhyRefused.MovementGone to "This movement is no longer available.",
            WhyRefused.MovementLogged to "That movement already has a logged set.",
            WhyRefused.ProposalSettled to "This proposal has already been answered.",
            WhyRefused.ProposalOutdated to "This suggestion is out of date. Nothing was applied.",
            WhyRefused.Other to "Gym could not accept this change. Try again.",
        )
        assertEquals(WhyRefused::class.java.declaredClasses.map { it.simpleName }.toSet(), reasons.keys.map { it.javaClass.simpleName }.toSet())
        inRoom {
            for ((why, words) in reasons) {
                refused.clear()
                refused += RefusedChange("$why", why)
                waitForIdle()
                onNodeWithText(words).assertIsDisplayed()
            }
        }
    }

    @Test
    fun `a line that could not be closed says so and stands again`() {
        closes = false
        refused += RefusedChange("1", WhyRefused.ChangedElsewhere)
        inRoom {
            tapSymbol("Dismiss")
            onNodeWithText("Gym could not dismiss this message. Try again.").assertIsDisplayed()

            mainClock.advanceTimeBy(11_000)
            waitForIdle()
            onNodeWithText("This changed elsewhere. Review the latest version.").assertIsDisplayed()

            closes = true
            tapSymbol("Dismiss")
            assertEquals(emptyList<RefusedChange>(), refused.toList())
        }
    }

    @Test
    fun `a message that passes stands before the line, which is there again after it`() {
        refused += RefusedChange("1", WhyRefused.WorkoutOpen)
        inRoom {
            store.answers = Kept.Refused(Refusal.ChangedElsewhere)
            editLegs()
            onNode(field("Routine name")).performTextReplacement("Longer legs")
            waitForIdle()
            onNodeWithText("Save").performClick()
            mainClock.advanceTimeBy(500)
            onNodeWithText("This changed elsewhere. Review the latest version.").assertIsDisplayed()
            onNodeWithText("Finish the open workout first.").assertDoesNotExist()

            mainClock.advanceTimeBy(11_000)
            waitForIdle()
            onNodeWithText("Finish the open workout first.").assertIsDisplayed()
        }
    }

    @Test
    fun `a routine says when it was last trained, and nothing until the log can tell`() {
        val chest = arms.copy(id = "chest", name = "Chest")
        val back = arms.copy(id = "back", name = "Back")
        val lastTrained = mapOf("legs" to LastTrained.DaysAgo(0), "arms" to LastTrained.DaysAgo(12), "chest" to LastTrained.Never)
        store = ProgramFake(listOf(legs, arms, chest, back), lastTrained = lastTrained)
        inRoom {
            onNode(hasText("Legs")).assert(hasText("3 movements · trained today"))
            onNode(hasText("Arms")).assert(hasText("1 movement · trained 12 days ago"))
            onNode(hasText("Chest")).assert(hasText("1 movement · never trained"))
            onNode(hasText("Back")).assert(hasText("1 movement"))
        }
    }

    @Test
    fun `no routine and no movement is said to be missing before all of them are here`() {
        store = ProgramFake(emptyList(), isWhole = false)
        inRoom {
            onNodeWithText("No routines yet").assertDoesNotExist()
            tapSymbol("New routine")
            tap("Add movement")
            onNode(hasSetTextAction()).performTextInput("Sled push")
            waitForIdle()
            onNodeWithText("No movement by that name.").assertDoesNotExist()

            store.complete()
            waitForIdle()
            onNodeWithText("No movement by that name.").assertIsDisplayed()
            goBack()
            goBack()
            onNodeWithText("No routines yet").assertIsDisplayed()
        }
    }

    @Test
    fun `a routine is made with a movement of one's own`() = inRoom {
        tapSymbol("New routine")
        onNode(field("Routine name")).performTextInput("Big routine")
        tap("Add movement")
        onNode(hasSetTextAction()).performTextInput("Sled push")
        waitForIdle()
        tap("Create “Sled push”")
        repeat(2) { tapSymbol("More sets") }
        onNode(field("Load, kg total")).performTextReplacement("72.5")
        waitForIdle()
        tap("Add")
        tap("Save")

        val sled = Movement("movement 2", "Sled push", Equipment.Barbell)
        val sleds = PlanLine("movement 2", List(2) { SetTarget(reps = null, loadKg = 72.5) })
        assertEquals(listOf("Legs", "Arms", "Big routine"), store.program.routines.map { it.name })
        assertEquals(listOf(sleds), store.saves.single().lines)
        assertEquals(listOf(MovementChange(null, sled)), store.saves.single().movements)

        // It is in sight on its own page, over the list.
        onNodeWithText("Big routine").assertIsDisplayed()
        onNodeWithContentDescription("Edit").assertIsDisplayed()
        assertEquals(listOf(HapticFeedbackType.Confirm), felt)
        goBack()
        onNodeWithContentDescription("New routine").assertIsDisplayed()
    }

    @Test
    fun `a new routine without a name is asked for one at Save, and what was built stays`() = inRoom {
        tapSymbol("New routine")
        tap("Add movement")
        tap("Back Squat")
        tap("Add")
        onNodeWithText("Name it to save it.", useUnmergedTree = true).assertDoesNotExist()
        tap("Save")
        onNodeWithText("Name it to save it.", useUnmergedTree = true).assertIsDisplayed()
        assertEquals(0, store.saves.size)

        // Once one was typed it is asked for at the next Save alone.
        for (name in listOf("Small routine", "", "Big routine")) {
            onNode(field("Routine name")).performTextReplacement(name)
            waitForIdle()
            onNodeWithText("Name it to save it.", useUnmergedTree = true).assertDoesNotExist()
        }
        tap("Save")
        assertEquals(listOf("back-squat"), store.saves.single().lines.map { it.movement })
    }

    @Test
    fun `movements are moved by TalkBack's actions, and removed by a swipe`() = inRoom {
        editLegs()
        onNode(startsWith("Chin-up")).performCustomAccessibilityActionWithLabel("Move up")
        waitForIdle()
        onNode(startsWith("Back Squat")).performTouchInput { swipeLeft() }
        waitForIdle()
        tap("Save")

        assertEquals(listOf("chin-up", "leg-curl"), store.saves.single().lines.map { it.movement })
    }

    @Test
    fun `a movement is dragged by its handle past the others`() = inRoom {
        editLegs()
        val row = onNode(startsWith("Back Squat"))
        row.performTouchInput {
            down(Offset(right - 20f, centerY))
            repeat(20) { moveBy(Offset(0f, 9f)) }
        }
        waitForIdle()
        row.performTouchInput { up() }
        waitForIdle()
        tap("Save")

        assertEquals(listOf("leg-curl", "chin-up", "back-squat"), store.saves.single().lines.map { it.movement })
    }

    @Test
    fun `Back asks before changes are lost, and only then`() = inRoom {
        editLegs()
        onNodeWithText("Save").assertIsNotEnabled()
        goBack()
        onNodeWithContentDescription("Edit").assertIsDisplayed()

        tapSymbol("Edit")
        onNode(field("Routine name")).performTextReplacement("Longer legs")
        waitForIdle()
        goBack()
        tap("Keep editing")
        onNodeWithText("Longer legs").assertIsDisplayed()

        goBack()
        tap("Discard")
        onNodeWithContentDescription("Edit").assertIsDisplayed()
        assertEquals(0, store.saves.size)
    }

    @Test
    fun `what is typed is there again after Android has ended the app`() = inRoom { restoration ->
        editLegs()
        onNode(field("Routine name")).performTextReplacement("Longer legs")
        waitForIdle()
        onNode(startsWith("Back Squat")).performClick()
        waitForIdle()
        onNode(field("Load, kg total")).performTextReplacement("102.")
        waitForIdle()
        restoration.emulateSaveAndRestore()
        waitForIdle()
        tap("Save")
        tap("Save")

        assertEquals("Longer legs", store.saves.single().name)
        assertEquals(List(3) { SetTarget(5, 102.0) }, store.saves.single().lines.first().sets)
    }

    @Test
    fun `an empty number is none and not nothing`() = inRoom {
        editLegs()
        onNode(startsWith("Back Squat")).performClick()
        waitForIdle()
        onNode(field("Load, kg total")).performTextReplacement("")
        onNode(field("Reps")).performTextReplacement("")
        waitForIdle()
        onNodeWithText("Max", useUnmergedTree = true).assertExists()
        tap("Save")
        tap("Save")

        assertEquals(List(3) { SetTarget(reps = null, loadKg = null) }, store.saves.single().lines.first().sets)
    }

    @Test
    fun `a comma is the mark where the language has one, and a point is taken for it`() {
        RuntimeEnvironment.setQualifiers("de-w412dp-h839dp-mdpi")

        inRoom {
            tap("Legs")
            tapSymbol("Bearbeiten")
            onNode(startsWith("Back Squat")).performClick()
            waitForIdle()
            val load = onNode(field("Gewicht, kg gesamt"))
            load.performTextReplacement("72.5")
            waitForIdle()
            assertEquals("72,5", load.fetchSemanticsNode().config[SemanticsProperties.EditableText].text)

            load.performTextReplacement("72,25")
            waitForIdle()
            tap("Speichern")
            tap("Speichern")
        }

        assertEquals(72.25, store.saves.single().lines.first().sets.first().loadKg)
    }

    @Test
    fun `a target that cannot be is said under its row, and is not taken`() = inRoom {
        editLegs()
        onNode(startsWith("Back Squat")).performClick()
        waitForIdle()
        onNode(field("Sets")).performTextReplacement("50")
        waitForIdle()
        onNodeWithText("Sets, 1 to 20.").assertIsDisplayed()
        onNodeWithText("Save").assertIsNotEnabled()

        onNode(field("Sets")).performTextReplacement("4")
        waitForIdle()
        onNodeWithText("Save").assertIsEnabled()
    }

    @Test
    fun `a movement that is in the routine cannot be added again, and an older name finds one`() = inRoom {
        tap("Arms")
        tapSymbol("Edit")
        tap("Add movement")
        assertEquals(1, onAllNodesWithText("Dumbbell Press").fetchSemanticsNodes().size)
        onNode(hasText("Dumbbell Press") and hasContentDescription("Already added")).assertIsDisplayed()

        onNode(hasSetTextAction()).performTextInput("underhand")
        waitForIdle()
        onNodeWithText("Chin-up").assertIsDisplayed()
        onNodeWithText("Bodyweight · was “Pull-up underhand”", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun `a movement to choose says its last set and when that was, by an older name too, and one never lifted nothing`() {
        val eightDaysAgo = LastTrained.DaysAgo(8)
        val lastSets = mapOf(
            "back-squat" to LastSet(102.5, 5, eightDaysAgo),
            "chin-up" to LastSet(0.0, 8, LastTrained.DaysAgo(0)),
            "leg-curl" to LastSet(0.0, 12, eightDaysAgo),
        )
        store = ProgramFake(listOf(arms), lastSets = lastSets)
        inRoom {
            tap("Arms")
            tapSymbol("Edit")
            tap("Add movement")
            onNode(hasText("Back Squat")).assert(hasText("Barbell · 102.5\u00A0×\u00A05 · 8 days ago"))
            onNode(hasText("Chin-up")).assert(hasText("Bodyweight · 8\u00A0reps · today"))
            onNode(hasText("Leg Curl")).assert(hasText("Machine · 0\u00A0×\u00A012 · 8 days ago"))
            onNode(hasText("Dumbbell Press")).assert(hasText("Dumbbells"))

            onNode(hasSetTextAction()).performTextInput("underhand")
            waitForIdle()
            onNode(hasText("Chin-up")).assert(hasText("Bodyweight · was “Pull-up underhand” · 8\u00A0reps · today"))

            // Its own name holds these words as well as the older one.
            onNode(hasSetTextAction()).performTextReplacement("up")
            waitForIdle()
            onNode(hasText("Chin-up")).assert(hasText("Bodyweight · 8\u00A0reps · today"))
        }
    }

    @Test
    fun `a routine's editor lists its workouts that are over, and a routine without one has no history`() {
        val trainings = listOf(
            Training("late", LocalDate.of(2026, 10, 15), countOfSets = 13, countOfMovements = 4),
            Training("early", LocalDate.of(2025, 12, 4), countOfSets = 1, countOfMovements = 1),
        )
        store = ProgramFake(listOf(legs, arms), trainings = mapOf("legs" to trainings))
        inRoom {
            editLegs()
            val list = onNode(hasScrollToIndexAction())
            list.performScrollToNode(hasText("Thu, Oct 15"))
            onNode(hasText("Thu, Oct 15")).assert(hasText("13 sets · 4 movements"))
            list.performScrollToNode(hasText("Delete routine"))
            onNode(hasText("Thu, Dec 4, 2025")).assert(hasText("1 set · 1 movement"))
            goBack()
            goBack()

            tap("Arms")
            tapSymbol("Edit")
            onNodeWithText("Delete routine").assertIsDisplayed()
            onNodeWithText("History").assertDoesNotExist()
        }
    }

    @Test
    fun `the movements to choose from come with what the log tells of them, and nothing is said or announced before`() {
        store = ProgramFake(
            listOf(legs, arms),
            foremost = listOf("back-squat"),
            lastTrained = mapOf("legs" to LastTrained.DaysAgo(8), "arms" to LastTrained.Never),
            lastSets = mapOf("back-squat" to LastSet(100.0, 5, LastTrained.DaysAgo(8))),
            isLogRead = false,
        )
        val announces = SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)
        inRoom {
            onNode(hasText("Legs")).assert(hasText("3 movements · trained 8 days ago"))
            onNode(hasText("Arms")).assert(hasText("1 movement · never trained"))

            tap("Arms")
            tapSymbol("Edit")
            tap("Add movement")
            onNode(hasSetTextAction()).assertIsDisplayed()
            listOf("The six", "All movements", "Back Squat").forEach { onNodeWithText(it).assertDoesNotExist() }

            store.isLogRead = true
            waitForIdle()
            onNodeWithText("The six").assertIsDisplayed()
            onNode(hasText("Back Squat")).assert(hasText("Barbell · 100\u00A0×\u00A05 · 8 days ago"))
            onNodeWithText("All movements").assertIsDisplayed()
            onAllNodes(announces).assertCountEquals(0)
        }
    }

    @Test
    fun `the history of a routine and the way to delete it come together, so that nothing moves under a finger`() {
        val day = Training("late", LocalDate.of(2026, 10, 15), countOfSets = 13, countOfMovements = 4)
        store = ProgramFake(listOf(arms), trainings = mapOf("arms" to listOf(day)), isLogRead = false)
        inRoom {
            tap("Arms")
            tapSymbol("Edit")
            onNodeWithText("Add movement").assertIsDisplayed()
            listOf("History", "Delete routine").forEach { onNodeWithText(it).assertDoesNotExist() }

            store.isLogRead = true
            waitForIdle()
            listOf("History", "Thu, Oct 15", "Delete routine").forEach { onNode(hasText(it)).assertIsDisplayed() }
            onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)).assertCountEquals(0)
        }
    }

    @Test
    fun `beside a log that is not whole every movement can be picked, without a last set, and a routine can be deleted`() {
        store = ProgramFake(
            listOf(arms),
            lastSets = mapOf("back-squat" to LastSet(100.0, 5, LastTrained.DaysAgo(8))),
            isWhole = false,
        )
        inRoom {
            tap("Arms")
            tapSymbol("Edit")
            onNodeWithText("Delete routine").assertIsDisplayed()

            tap("Add movement")
            onNode(hasText("Back Squat")).assert(hasText("Barbell"))
            tap("Back Squat")
            tap("Add")
            tap("Save")
            assertEquals(arms.lines.map { it.movement } + "back-squat", store.saves.single().lines.map { it.movement })
        }
    }

    @Test
    fun `a routine is deleted only after the question`() = inRoom {
        onNodeWithText("Legs").performTouchInput { longClick() }
        waitForIdle()
        tap("Delete routine")
        tap("Cancel")
        assertEquals(2, store.program.routines.size)

        onNodeWithText("Legs").performTouchInput { swipeLeft() }
        waitForIdle()
        onNodeWithText("Your past Legs workouts stay in the log.").assertIsDisplayed()
        tap("Delete routine")
        assertEquals(listOf("Arms"), store.program.routines.map { it.name })
    }

    @Test
    fun `a routine that is deleted in its editor closes both of its pages`() = inRoom {
        editLegs()
        tap("Delete routine")
        onNode(hasText("Delete routine") and hasAnyAncestor(isDialog())).performClick()
        waitForIdle()

        onNodeWithContentDescription("New routine").assertIsDisplayed()
        assertEquals(listOf("Arms"), store.program.routines.map { it.name })
    }

    @Test
    fun `one form after another holds its own movement`() = inRoom {
        editLegs()
        onNode(startsWith("Back Squat")).performClick()
        waitForIdle()
        tapSymbol("Close")
        onNode(startsWith("Leg Curl")).performClick()
        waitForIdle()

        onNode(field("Name")).assertTextContains("Leg Curl")
        onNodeWithText("Save").assertIsNotEnabled()
    }

    @Test
    fun `a routine that has gone meanwhile says so`() = inRoom {
        tap("Legs")
        runOnUiThread { runBlocking { store.delete("legs") } }
        waitForIdle()

        onNodeWithText("That routine is no longer in your program").assertIsDisplayed()
    }

    @Test
    fun `a routine that is not here is called gone only once all of the gym is here`() {
        store = ProgramFake(listOf(legs, arms), isWhole = false)
        inRoom {
            tap("Legs")
            runOnUiThread { runBlocking { store.delete("legs") } }
            waitForIdle()
            onNodeWithText("Routine not on this phone yet").assertIsDisplayed()
            onNodeWithText("needs a connection to finish syncing", substring = true).assertIsDisplayed()

            store.complete()
            waitForIdle()
            onNodeWithText("That routine is no longer in your program").assertIsDisplayed()
        }
    }

    @Test
    fun `a refusal leaves the editor open and says why`() = inRoom {
        store.answers = Kept.Refused(Refusal.ChangedElsewhere)
        editLegs()
        onNode(field("Routine name")).performTextReplacement("Longer legs")
        waitForIdle()
        onNodeWithText("Save").performClick()
        mainClock.advanceTimeBy(500)

        onNodeWithText("This changed elsewhere. Review the latest version.").assertIsDisplayed()
        onNodeWithText("Longer legs").assertIsDisplayed()
    }
}
