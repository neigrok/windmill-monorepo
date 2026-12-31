package works.windmill.roadmap.graph

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.toPixelMap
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
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.click
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pinch
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.Instant
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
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
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.does
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.tap
import works.windmill.roadmap.type
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class GraphPageTest {
    // In the middle of a phone 412 dp wide, under a bar of 64 and over a foot of 68.
    private val big = FakeRoadmap(
        "big",
        "Big roadmap",
        listOf(
            FakeStep("one", "First task", seat = 0f to 0f),
            FakeStep("two", "Second task", hue = Hue.Olive, after = setOf("one"), seat = -100f to 100f),
            FakeStep("three", "Third task", after = setOf("one"), seat = 100f to 200f),
            FakeStep("map", "Small tasks", opens = OpenedRoadmap("small", counts = Counts(0, 1)), seat = -100f to 200f),
        ),
    )
    private val small = FakeRoadmap("small", "Small roadmap", listOf(FakeStep("only", "Only task")))
    private var store = RoadmapFake(listOf(big, small))
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }

    private val map = hasContentDescription("Graph, ", substring = true)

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
                    WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work)) }
                }
            }
            waitForIdle()
            steps(restoration)
        }

    private fun onGraph(steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) = inRoom { restoration ->
        tapSymbol("Show Graph")
        steps(restoration)
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onNode(hasContentDescription(says) and hasClickAction()).performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.touch(gesture: TouchInjectionScope.() -> Unit) {
        onNode(map).performTouchInput {
            // Long enough after the last one not to be a double tap with it.
            advanceEventTime(1_000)
            gesture()
        }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.select(step: String) {
        onNode(onMap(step)).performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    private fun onMap(step: String) = hasContentDescription("$step, ", substring = true) and hasAnyAncestor(map)

    // Where a step is seen, which is where TalkBack finds it.
    private fun AndroidComposeUiTest<ComponentActivity>.place(step: String): Offset =
        onNode(onMap(step)).fetchSemanticsNode().boundsInRoot.center.run { Offset(x.roundToInt().toFloat(), y.roundToInt().toFloat()) }

    private fun AndroidComposeUiTest<ComponentActivity>.said(within: SemanticsMatcher) =
        onAllNodes(within).fetchSemanticsNodes().map { it.config[SemanticsProperties.ContentDescription].single() }

    private fun AndroidComposeUiTest<ComponentActivity>.steps() = said(hasClickAction() and hasAnyAncestor(map))

    private fun AndroidComposeUiTest<ComponentActivity>.selected() = said(
        hasAnyAncestor(map) and SemanticsMatcher("is selected") { it.config.getOrNull(SemanticsProperties.Selected) == true },
    )

    private fun AndroidComposeUiTest<ComponentActivity>.shows(symbol: String) =
        onAllNodes(hasContentDescription(symbol)).fetchSemanticsNodes().isNotEmpty()

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    @Test
    fun `a step is selected by a tap beside its disc, and let go by one on the empty map or by Back`() = onGraph {
        val second = place("Second task")
        touch { click(second + Offset(17f, 16f)) }
        assertEquals(listOf("Second task, Locked, Learn"), selected())
        assertEquals("a selection moves nothing", second, place("Second task"))

        touch { click(second + Offset(30f, 0f)) }
        assertEquals(emptyList<String>(), selected())

        touch { click(place("Third task")) }
        goBack()
        assertEquals(emptyList<String>(), selected())
        assertTrue("Back has left the Graph where it is", shows("Show Board"))
    }

    @Test
    fun `what is done on the Graph is on the Board, and the other way round`() = onGraph {
        onNode(onMap("First task")).performCustomAccessibilityActionWithLabel("Complete")
        waitForIdle()
        val opened = listOf("First task, Done, Build", "Second task, Up next, Learn", "Third task, Up next, Build")
        assertEquals(opened, steps().take(3))

        tapSymbol("Show Board")
        onNode(hasText("Second task") and hasClickAction()).performCustomAccessibilityActionWithLabel("Complete")
        onNode(hasText("Third task") and hasClickAction()).performCustomAccessibilityActionWithLabel("Open in Graph")
        waitForIdle()

        assertEquals(listOf("Third task, Up next, Build"), selected())
        assertEquals(Offset(206f, 418f), place("Third task"))
        assertTrue("Second task, Done, Learn" in steps())
    }

    @Test
    fun `a new step is selected and brought into the middle once it is made`() = onGraph {
        onNode(onMap("Third task")).performCustomAccessibilityActionWithLabel("Add next step")
        waitForIdle()
        onNode(hasSetTextAction() and (hasContentDescription("Name this step") or hasText("Name this step")))
            .performTextReplacement("Fourth task")
        onNode(hasText("Create") and hasClickAction()).performClick()
        waitForIdle()

        assertEquals(listOf("Fourth task, Locked, Sky"), selected())
        assertEquals(Offset(206f, 418f), place("Fourth task"))
        assertEquals("three", store.steps("big").last().after.single())
    }

    @Test
    fun `a finger moves the map as far as it goes, and a quick one lets it run on`() = onGraph {
        val before = place("First task")
        touch {
            down(center)
            moveBy(Offset(20f, 0f))
            moveBy(Offset(30f, 40f), delayMillis = 500)
            advanceEventTime(500)
            up()
        }
        assertEquals("the first of it only tells what it is", before + Offset(30f, 40f), place("First task"))
        assertTrue("every step is still in sight", !shows("Fit"))

        val held = place("First task")
        touch { swipe(center, center + Offset(0f, -60f), durationMillis = 60) }
        assertTrue("it ran on past the finger", place("First task").y < held.y - 100)

        repeat(5) { touch { swipe(center, center + Offset(0f, 300f), durationMillis = 60) } }
        assertEquals("its upper edge stops in the middle", 418f, place("First task").y)
        repeat(5) { touch { swipe(center, center + Offset(150f, 0f), durationMillis = 60) } }
        assertEquals("and so does its left one", 206f, place("Second task").x)
    }

    @Test
    fun `a finger that comes down while the map runs on stops it and selects nothing`() = onGraph {
        mainClock.autoAdvance = false
        onNode(map).performTouchInput { swipe(center, center + Offset(0f, -60f), durationMillis = 60) }
        mainClock.advanceTimeBy(100)
        val running = place("Second task")
        onNode(map).performTouchInput { click(running) }
        mainClock.advanceTimeBy(1_000)
        val stopped = place("Second task")
        mainClock.advanceTimeBy(1_000)

        assertEquals(stopped, place("Second task"))
        assertEquals(emptyList<String>(), selected())
        assertTrue("it had begun to run", running != stopped)
    }

    @Test
    fun `the side edges are left to the gesture of Back`() = onGraph {
        runOnUiThread {
            val edges = WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.systemGestures(), Insets.of(30, 0, 30, 0))
                .build()
            ViewCompat.dispatchApplyWindowInsets(activity!!.window.decorView, edges)
        }
        waitForIdle()
        val before = place("First task")

        touch { swipe(Offset(10f, 300f), Offset(160f, 300f)) }
        touch { swipe(Offset(400f, 300f), Offset(250f, 300f)) }
        assertEquals(before, place("First task"))

        touch { swipe(Offset(40f, 300f), Offset(90f, 300f), durationMillis = 1_000) }
        assertTrue(place("First task").x > before.x)
    }

    @Test
    fun `two fingers pinch the map around what is between them, and Fit shows it whole again`() = onGraph {
        val before = place("Third task")
        touch {
            val between = place("Third task")
            pinch(between - Offset(20f, 0f), between - Offset(50f, 0f), between + Offset(20f, 0f), between + Offset(50f, 0f))
        }
        val near = place("Third task")
        assertTrue("$near is where $before was", (near - before).getDistance() < 8)
        assertTrue(place("First task").y < before.y - 250)

        tapSymbol("Fit")
        assertEquals(before, place("Third task"))
        assertTrue("there is nothing left to fit", !shows("Fit"))
    }

    @Test
    fun `a double tap brings the map nearer, and one that is held zooms with the finger`() = onGraph {
        val across = { place("Third task").x - place("Second task").x }
        val whole = across()
        touch { doubleClick(Offset(206f, 400f)) }
        assertEquals(whole * 2, across(), 1f)

        touch {
            click(Offset(206f, 400f))
            advanceEventTime(100)
            down(Offset(206f, 400f))
            moveBy(Offset(0f, -30f))
            moveBy(Offset(0f, -120f))
            up()
        }
        assertEquals(whole, across(), 1f)
        assertEquals(emptyList<String>(), selected())
    }

    @Test
    fun `the map is where it was left after a look at the Board, and after Android has ended the app`() = onGraph { restoration ->
        touch { doubleClick(Offset(206f, 300f)) }
        touch { click(place("First task")) }
        val left = place("First task")

        tapSymbol("Show Board")
        tapSymbol("Show Graph")
        assertEquals(left, place("First task"))

        restoration.emulateSaveAndRestore()
        waitForIdle()
        assertEquals(left, place("First task"))
        assertEquals(listOf("First task, Up next, Build"), selected())
    }

    @Test
    fun `each roadmap opens on its Graph or its Board as it was left, also in an app started anew`() {
        onGraph {
            tap("Big roadmap")
            tap("All roadmaps…")
            tap("Small roadmap")
            assertTrue(shows("Show Graph"))

            tap("Small roadmap")
            tap("All roadmaps…")
            tap("Big roadmap")
            assertTrue(shows("Show Board"))
        }

        inRoom {
            assertTrue(shows("Show Board"))
            tap("Big roadmap")
            tap("Find a step")
        }
        inRoom { assertTrue(shows("Show Graph")) }
    }

    @Test
    fun `Next leads to a step that can be done once none is in sight, and lists them all`() {
        val far = big.steps.map { if (it.id == "map") it.copy(after = setOf("one")) else it } +
            FakeStep("four", "Last task", seat = 100f to 1_500f, after = setOf("three")) +
            FakeStep("five", "Other task", seat = -100f to 0f)
        store = RoadmapFake(listOf(big.copy(steps = far)))

        onGraph {
            assertTrue(!shows("Next"))
            select("Last task")
            goBack()
            tapSymbol("Next")
            assertEquals(listOf("First task, Up next, Build"), selected())

            select("Last task")
            goBack()
            onNode(hasContentDescription("Next")).performTouchInput { longClick() }
            waitForIdle()
            assertEquals(1, onAllNodes(hasText("2 up next")).fetchSemanticsNodes().size)
            onNode(hasText("Other task") and hasClickAction()).performClick()
            waitForIdle()
            assertEquals(listOf("Other task, Up next, Build"), selected())
        }
    }

    @Test
    fun `TalkBack finds every step in the order of a walk, a window at a time, and what the map leads to`() {
        val many = List(120) { FakeStep("$it", "Task ${it + 1}") }
        store = RoadmapFake(listOf(FakeRoadmap("many", "Many tasks", many)))

        onGraph {
            assertEquals(listOf("Graph, 0 of 120 done. The Board lists every step."), said(map))
            assertEquals(List(50) { "Task ${it + 1}, Up next, Build" }, steps())
            val order = onAllNodes(hasClickAction() and hasAnyAncestor(map)).fetchSemanticsNodes()
            assertEquals(List(50) { it.toFloat() }, order.map { it.config[SemanticsProperties.TraversalIndex] })

            val scroll = { by: Float ->
                onNode(map).performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, by) }
                waitForIdle()
            }
            scroll(800f)
            assertEquals("Task 51, Up next, Build", steps().first())
            scroll(800f)
            scroll(800f)
            assertEquals(listOf("Task 101, Up next, Build", "Task 120, Up next, Build"), steps().run { listOf(first(), last()) })
            scroll(-800f)
            assertEquals("Task 51, Up next, Build", steps().first())

            select("Task 60")
            assertEquals(listOf("Task 60, Up next, Build"), selected())

            onNode(map).performCustomAccessibilityActionWithLabel("Show Board")
            waitForIdle()
            assertTrue(shows("Show Graph"))
        }
    }

    @Test
    fun `a step out of sight waits for TalkBack at the edge it lies behind`() = onGraph {
        touch { doubleClick(Offset(206f, 200f)) }
        touch { doubleClick(Offset(206f, 200f)) }

        assertEquals(839f - 68f - 24f, place("Third task").y)
    }

    @Test
    fun `a search and a choice of several steps are the Board's`() = onGraph {
        onNode(hasText("Big roadmap") and hasClickAction()).performClick()
        onNode(hasText("Find a step") and hasClickAction()).performClick()
        waitForIdle()
        tapSymbol("Close")
        assertTrue(shows("Show Graph") && !shows("Show Board"))

        tapSymbol("Show Graph")
        onNode(onMap("First task")).performCustomAccessibilityActionWithLabel("Select")
        waitForIdle()
        assertEquals(1, onAllNodes(hasText("1 selected")).fetchSemanticsNodes().size)
    }

    @Test
    fun `the selected step opens its page, and Back leads to the Graph with the step still selected`() = onGraph {
        val before = place("Second task")
        touch { click(before) }
        onNode(hasContentDescription("Second task, Locked, Learn") and hasClickAction() and !hasAnyAncestor(map)).performClick()
        waitForIdle()
        onNode(hasSetTextAction() and hasText("Second task")).performTextReplacement("Renamed task")
        tapSymbol("Save")

        goBack()
        assertEquals(listOf("Renamed task, Locked, Learn"), selected())
        assertEquals(before, place("Renamed task"))
    }

    @Test
    fun `a step's page leads to its place on the Graph`() = onGraph {
        tapSymbol("Show Board")
        onNode(hasText("Third task") and hasClickAction()).performClick()
        waitForIdle()
        tapSymbol("Open the menu")
        onNode(hasText("Open in Graph") and hasClickAction()).performClick()
        waitForIdle()

        assertEquals(listOf("Third task, Locked, Build"), selected())
        assertEquals(Offset(206f, 418f), place("Third task"))
    }

    @Test
    fun `the step that is selected goes with its deletion, and the foot is as it was`() = onGraph {
        touch { click(place("Third task")) }
        store.change("big") { steps -> steps.filter { it.id != "three" } }
        waitForIdle()

        assertEquals(emptyList<String>(), selected())
        onAllNodes(hasContentDescription("New step")).onFirst().performClick()
        waitForIdle()
        assertEquals(1, onAllNodes(hasText("Create") and hasClickAction()).fetchSemanticsNodes().size)
    }

    @Test
    fun `a hand feels the step it finds, the question before a deletion, what is done and what is not`() = onGraph {
        val second = place("Second task")
        touch { click(second) }
        touch { click(second + Offset(0f, 200f)) }
        assertEquals(emptyList<String>(), selected())
        assertEquals(listOf(HapticFeedbackType.SegmentTick), felt)

        onNode(onMap("Second task")).performCustomAccessibilityActionWithLabel("Delete step")
        waitForIdle()
        assertEquals(HapticFeedbackType.LongPress, felt.last())
        onNode(hasText("Delete step") and hasClickAction()).performClick()
        waitForIdle()
        assertEquals(HapticFeedbackType.Confirm, felt.last())

        store.refusal = Refusal.ChangedElsewhere
        onNode(onMap("First task")).performCustomAccessibilityActionWithLabel("Complete")
        waitForIdle()
        assertEquals(HapticFeedbackType.Reject, felt.last())
    }

    @Test
    fun `what is done is felt once, as it is done and not as it is asked for`() = onGraph {
        does("Complete", onMap("First task"))
        does("Reset", onMap("First task"))
        assertEquals(listOf(HapticFeedbackType.Confirm), felt)
        wait(seconds = 3)

        store.held = CompletableDeferred()
        does("Reset", onMap("First task"))
        assertEquals(1, felt.size)
        store.held?.complete(Unit)
        waitForIdle()
        assertEquals(List(2) { HapticFeedbackType.Confirm }, felt)

        does("Select", onMap("First task"))
        tap("Recolor")
        tap("Plum")
        assertEquals(List(3) { HapticFeedbackType.Confirm }, felt)

        store.refusal = Refusal.KeepsOneStart
        does("Delete step", "First task")
        assertEquals(List(3) { HapticFeedbackType.Confirm } + HapticFeedbackType.Reject, felt)

        store.refusal = null
        tap("Big roadmap")
        tap("Roadmap details")
        tap("Guide")
        tap("Add guide")
        type("Two steps a day.", "What are you working toward?")
        tapSymbol("Save")
        assertEquals(HapticFeedbackType.Confirm, felt.last())
        assertEquals(5, felt.size)
    }

    @Test
    fun `a tick that can be taken back says so on the Graph`() = onGraph {
        does("Complete", onMap("First task"))
        onNode(onMap("First task")).assert(hasStateDescription("Done. Use the Reset action to take it back."))

        wait(seconds = 3)
        onNode(onMap("First task")).assert(!hasStateDescription("Done. Use the Reset action to take it back."))
    }

    @Test
    fun `a crowd of steps looks the same under a finger that moves it and once it is let go`() {
        val crowd = List(900) { at ->
            FakeStep(
                "$at",
                hue = Hue.entries[at % 6],
                after = setOfNotNull("${at - 1}".takeIf { at > 0 }),
                doneAt = Instant.EPOCH,
                seat = (at % 30) * 60f to (at / 30) * 60f,
            )
        }
        store = RoadmapFake(listOf(FakeRoadmap("crowd", "Crowd", crowd)))

        onGraph {
            // Nearer, so that the finger brings steps in that were out of sight.
            touch { doubleClick(center) }
            val pixels = { onNode(map).captureToImage().toPixelMap().buffer.copyOf() }
            // Edges are smoothed otherwise in a picture that is stretched.
            val differ = { one: IntArray, other: IntArray ->
                one.indices.count { at -> listOf(0, 8, 16).any { abs((one[at] shr it and 255) - (other[at] shr it and 255)) > 60 } }
            }

            // The first way stretches the picture that was taken, and the second leads out of it.
            for ((one, other) in listOf(Offset(-1f, 3f) to Offset(2f, 3f), Offset(-30f, 0f) to Offset(-30f, 0f))) {
                val before = pixels()
                onNode(map).performTouchInput {
                    down(1, center - Offset(50f, 0f))
                    down(2, center + Offset(50f, 0f))
                }
                // Drawn after each move, as on a phone.
                val held = List(8) {
                    onNode(map).performTouchInput {
                        updatePointerBy(1, one)
                        updatePointerBy(2, other)
                        move(delayMillis = 100)
                    }
                    waitForIdle()
                    pixels()
                }.last()
                onNode(map).performTouchInput {
                    up(1)
                    up(2)
                }
                waitForIdle()
                val left = pixels()

                assertTrue("${differ(before, left)} pixels moved", differ(before, left) > 40_000)
                assertTrue("${differ(held, left)} pixels jump", differ(held, left) < 12_000)
            }
        }
    }
}
