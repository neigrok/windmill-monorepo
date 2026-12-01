package works.windmill.gym.ui

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import works.windmill.gym.spelled
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.gym.presentation.GymPreferences
import works.windmill.gym.presentation.Ladder
import works.windmill.gym.presentation.Routine
import works.windmill.gym.presentation.RoutineDraft
import works.windmill.gym.presentation.SetTarget
import works.windmill.gym.presentation.TrainingSet
import works.windmill.gym.store.Deletion
import works.windmill.gym.store.EngineRoomFixture
import works.windmill.gym.store.FinishOutcome
import works.windmill.gym.store.GymResult
import works.windmill.platform.storage.AtomicDocument
import works.windmill.platform.telemetry.Telemetry
import works.windmill.sync.engine.Reply
import works.windmill.sync.engine.nextPush
import works.windmill.sync.modelserver.ModelServer
import androidx.compose.ui.test.performScrollToIndex

// The quiet ledger logger: the words the old screen drew are now said by the controls that own them,
// and each pin here reads a control by its name. Signed in and synced with the account's log, so a
// set that is logged lands and the last-time read has somewhere to come from.
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi")
class LoggerScreenTests {
    @get:Rule
    val compose = createComposeRule()

    @get:Rule
    val tmp = TemporaryFolder()

    private fun logger(
        scope: CoroutineScope,
        history: Boolean = false,
        logged: Boolean = false,
        loggedTwice: Boolean = false,
        lastTimeDown: Boolean = false,
        unanswered: Boolean = false,
        haptics: HapticFeedback? = null,
        preferences: GymPreferences = GymPreferences(),
        say: (String?) -> Unit = {},
        onFinish: () -> Unit = {},
        onHide: () -> Unit = {},
        server: ModelServer = EngineRoomFixture.server(),
    ): EngineRoomFixture {
        // No delete window here, so a deleted set settles the moment it is deleted.
        val room = EngineRoomFixture(tmp.newFolder(), scope, undoWindowMs = 0)
        // On the wall clock, which the screen's own clocks read; last time is from yesterday.
        val today = System.currentTimeMillis()
        room.now = if (history) today - 86_400_000 else today
        runBlocking {
            room.select("u1")
            // Unread, the account's log cannot say a movement was never trained, so the last-time read misses.
            if (!lastTimeDown) room.pull(server)
            if (preferences != GymPreferences()) room.seedFeedback(preferences)
            if (history) {
                val pushB = (room.store.routines.saveRoutine(RoutineDraft(name = "Push B").adding("bench-press")) as GymResult.Ok).value
                room.store.workout.start(pushB.id)
                room.store.workout.choose("bench-press")
                room.store.workout.logSet(80.0, 6)
                room.now += 60_000
                assertTrue(room.store.workout.finish() is FinishOutcome.Closed)
                room.now = today
            }
            room.startExternalWorkout()
            room.store.workout.choose("bench-press")
            room.store.workout.choose("barbell-row")
            room.store.workout.choose("cable-fly")
            room.store.workout.choose("bench-press")
            if (unanswered) room.sync(server)
            if (logged || loggedTwice) room.store.workout.logSet(60.0, 5)
            if (loggedTwice) room.store.workout.logSet(65.0, 5)
            // The set's send went out and never came back, so it may already be on the log.
            if (unanswered) {
                room.engine.releaseHeld(true)
                room.engine.nextPush()
            } else if (logged || loggedTwice || history) room.sync(server)
            room.store.refreshEngine()
        }
        room.store.observeEngine()
        compose.setContent {
            CompositionLocalProvider(LocalHapticFeedback provides (haptics ?: LocalHapticFeedback.current)) {
                LoggerBinding(room.store).let { LoggerScreen(it, it, say = say, onFinish = onFinish, onHide = onHide) }
            }
        }
        return room
    }

    @Test
    fun aFailedNumericWriteKeepsItsRecoverySentenceWithoutLeakingToAnotherStore() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        var broken = false
        val failures = mutableListOf<String>()
        val telemetry = object : Telemetry {
            override fun event(name: String, properties: Map<String, String>) = Unit
            override fun failure(operation: String, error: Throwable, properties: Map<String, String>) { failures += operation }
        }
        val first = EngineRoomFixture(tmp.newFolder(), scope, telemetry = telemetry,
            controlsWrite = { file, bytes ->
                if (broken) throw IOException("fixture write failure")
                AtomicDocument.write(file, bytes)
            })
        val other = EngineRoomFixture(tmp.newFolder(), scope)
        val current = mutableStateOf(first.store)
        val showing = mutableStateOf(true)
        val reason = "The workout could not be saved safely. Restart the app to recover it."
        try {
            runBlocking {
                first.select("A")
                first.startExternalWorkout()
                first.store.workout.choose("bench-press")
                first.store.workout.editRack(60.0, 5)
                other.select("B")
                other.startExternalWorkout()
                other.store.workout.choose("bench-press")
            }
            compose.setContent { if (showing.value) GymMaterial { LoggerBinding(current.value).let { LoggerScreen(it, it, {}, {}) } } }
            compose.onNodeWithContentDescription("Load, kg total").performClick().performTextReplacement("61")
            val before = compose.runOnIdle {
                broken = true
                first.controlsFile.readText()
            }
            compose.onNodeWithContentDescription("Load, kg total").performImeAction()
            compose.onNodeWithText(reason).performScrollTo().assertIsDisplayed()
            compose.onNodeWithContentDescription("Load, kg total").assertIsNotEnabled()
            // A real disabled button: accessibility reads it as disabled, and a tap logs nothing.
            compose.onNodeWithText("Log set").assertIsNotEnabled()
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
                .performClick()
            compose.runOnIdle {
                assertEquals(emptyList<TrainingSet>(), first.store.workout.sets)
                assertEquals(listOf("gym.editRack"), failures)
                assertEquals(before, first.controlsFile.readText())
                current.value = other.store
            }
            compose.onNodeWithText(reason).assertDoesNotExist()
            compose.onNodeWithContentDescription("Load, kg total").performClick().performTextReplacement("42")
            compose.onNodeWithContentDescription("Load, kg total").performImeAction()
            compose.runOnIdle {
                assertEquals(42.0, other.store.workout.rack!!.weightKg, 0.0)
                assertEquals(60.0, first.store.workout.rack!!.weightKg, 0.0)
            }
            val recovery = compose.runOnIdle {
                broken = false
                first.scope.async { first.freshStore().also { it.connect(first.account()) } }
            }
            compose.waitUntil(10_000) { compose.runOnIdle { recovery.isCompleted } }
            val restored = runBlocking { recovery.await() }
            compose.runOnIdle { current.value = restored }
            compose.onNodeWithText(reason).assertDoesNotExist()
            compose.onNodeWithContentDescription("Load, kg total").assertTextEquals("60").assertIsEnabled()
            compose.onNodeWithContentDescription("Load, kg total").performClick().performTextReplacement("61")
            compose.onNodeWithContentDescription("Load, kg total").performImeAction()
            compose.runOnIdle {
                assertEquals(61.0, restored.workout.rack!!.weightKg, 0.0)
                assertEquals(listOf("gym.editRack"), failures)
            }
        } finally {
            compose.runOnIdle { showing.value = false }
            compose.waitForIdle()
            scope.cancel()
            first.close()
            other.close()
        }
    }

    @Test
    fun logSetCommitsTheFocusedSignedBufferOnceAndStaysSilent() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val sensations = mutableListOf<HapticFeedbackType>()
        val haptic = object : HapticFeedback {
            override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) { sensations += hapticFeedbackType }
        }
        try { logger(scope, haptics = haptic).use { room ->
            val load = compose.onNodeWithContentDescription("Load, kg total")
            load.performClick().performTextReplacement("12,5")
            compose.runOnIdle {
                assertEquals(20.0, room.store.workout.rack!!.weightKg, 0.0)
                assertEquals(emptyList<TrainingSet>(), room.store.workout.sets)
            }
            compose.onNodeWithText("Log set").performClick()
            compose.runOnIdle {
                val saved = room.store.workout.sets.single()
                assertEquals(saved.copy(weightKg = 12.5, reps = 5, exerciseId = "bench-press", setNumber = null), saved)
                assertEquals(emptyList<HapticFeedbackType>(), sensations)
            }
        } } finally { scope.cancel() }
    }

    @Test
    fun rawRackBandsAndRepsBoundsStayConsistentUntilLogging() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use { room ->
            val load = compose.onNodeWithContentDescription("Load, kg total")
            load.performClick().performTextReplacement("10")
            compose.onNodeWithText("+1").performClick()
            load.assertTextEquals("11")
            val reps = compose.onNodeWithContentDescription("Reps")
            reps.performClick().performTextReplacement("99")
            reps.performImeAction()
            compose.onNodeWithContentDescription("Increase Reps").assertIsNotEnabled()
            reps.performClick().performTextReplacement("5")
            compose.onNodeWithContentDescription("Increase Reps").assertIsEnabled().performClick()
            reps.assertTextEquals("6")
            reps.performTextReplacement("1")
            reps.performImeAction()
            compose.onNodeWithContentDescription("Decrease Reps").assertIsNotEnabled()
            reps.performClick().performTextReplacement("5")
            compose.onNodeWithContentDescription("Decrease Reps").assertIsEnabled().performClick()
            reps.assertTextEquals("4")
            compose.runOnIdle { assertEquals(emptyList<TrainingSet>(), room.store.workout.sets) }
            compose.onNodeWithText("Log set").performClick()
            compose.runOnIdle {
                val saved = room.store.workout.sets.single()
                assertEquals(saved.copy(weightKg = 11.0, reps = 4, exerciseId = "bench-press", setNumber = null), saved)
            }
        } } finally { scope.cancel() }
    }

    @Test
    fun aTypedLoadSurvivesTheTapOnRepsAndAnUnreadableOneKeepsTheRackAndItsRefusal() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use { room ->
            val load = compose.onNodeWithContentDescription("Load, kg total")
            load.performClick().performTextReplacement("1e999")
            compose.onNodeWithText("Log set").performClick()
            compose.onNodeWithText("That is not a number yet.").assertExists()
            load.assertTextEquals("1e999")
            compose.runOnIdle {
                assertEquals(20.0, room.store.workout.rack!!.weightKg, 0.0)
                assertEquals(emptyList<TrainingSet>(), room.store.workout.sets)
            }
            compose.onNodeWithContentDescription("Reps").performClick()
            load.assertTextEquals("1e999")
            compose.onNodeWithText("That is not a number yet.").assertExists()
            compose.runOnIdle { assertEquals(20.0, room.store.workout.rack!!.weightKg, 0.0) }
            load.performClick().performTextReplacement("82.5")
            compose.onNodeWithContentDescription("Reps").performClick()
            load.assertTextEquals("82.5")
            compose.onNodeWithText("That is not a number yet.").assertDoesNotExist()
            compose.runOnIdle { assertEquals(82.5, room.store.workout.rack!!.weightKg, 0.0) }
            compose.onNodeWithContentDescription("Reps").performTextReplacement("7")
            compose.onNodeWithText("Log set").performClick()
            compose.runOnIdle {
                val saved = room.store.workout.sets.single()
                assertEquals(saved.copy(weightKg = 82.5, reps = 7, exerciseId = "bench-press", setNumber = null), saved)
            }
        } } finally { scope.cancel() }
    }

    @Test
    fun aTypedLoadIsKeptWhenTheRackLeavesByHideFinishOrAMove() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val left = mutableListOf<String>()
        try { logger(scope, logged = true, onFinish = { left += "finish" }, onHide = { left += "hide" }).use { room ->
            val load = compose.onNodeWithContentDescription("Load, kg total")
            load.performClick().performTextReplacement("82.5")
            compose.onNodeWithContentDescription("Hide workout").performClick()
            compose.runOnIdle { assertEquals(82.5 to listOf("hide"), room.store.workout.rack!!.weightKg to left.toList()) }
            load.performClick().performTextReplacement("85")
            compose.onNodeWithText("Finish").performClick()
            compose.runOnIdle { assertEquals(85.0 to listOf("hide", "finish"), room.store.workout.rack!!.weightKg to left.toList()) }
            load.performClick().performTextReplacement("1e999")
            compose.onNodeWithContentDescription("Hide workout").performClick()
            load.assertTextEquals("1e999")
            compose.onNodeWithText("That is not a number yet.").assertExists()
            compose.runOnIdle { assertEquals(85.0, room.store.workout.rack!!.weightKg, 0.0) }
            load.performClick().performTextReplacement("87.5")
            val kept = mutableListOf<Double>()
            compose.runOnIdle {
                val next = place().fetchSemanticsNode().config[SemanticsActions.CustomActions].single { it.label == "Next movement" }
                next.action()
                kept += room.store.workout.rack!!.weightKg
            }
            compose.onNode(hasContentDescription("Exercise 2 of 3")).assertExists()
            assertEquals("the typed load was written to bench press before the move", listOf(87.5), kept)
        } } finally { scope.cancel() }
    }

    @Test
    fun steppingTheRackBetweenTwentyAndTwentyTwoAndAHalfKeepsItsPanelHeight() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use { room ->
            val load = compose.onNodeWithContentDescription("Load, kg total")
            val panel = compose.onNodeWithTag("Numeric rack")
            load.assertTextEquals("20")
            val heights = listOf("+2.5" to "22.5", "−2.5" to "20").map { (step, shown) ->
                val before = panel.getBoundsInRoot().height
                compose.onNodeWithText(step).performClick()
                load.assertTextEquals(shown)
                before to panel.getBoundsInRoot().height
            }
            compose.runOnIdle { assertEquals(20.0, room.store.workout.rack!!.weightKg, 0.0) }
            assertEquals(List(2) { heights[0].first to heights[0].first }, heights)
        } } finally { scope.cancel() }
    }

    @Test
    fun anExternalWorkoutWithoutARoutineKeepsItsPickerAndReopensAfterLogging() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val events = mutableListOf<Pair<String, Map<String, String>>>()
        val failures = mutableListOf<String>()
        val telemetry = object : Telemetry {
            override fun event(name: String, properties: Map<String, String>) { events += name to properties }
            override fun failure(operation: String, error: Throwable, properties: Map<String, String>) { failures += operation }
        }
        val server = EngineRoomFixture.server()
        try { EngineRoomFixture(tmp.newFolder(), scope, telemetry = telemetry).use { room ->
            room.now = System.currentTimeMillis()
            val external = runBlocking {
                EngineRoomFixture(tmp.newFolder(), scope).use { source ->
                    source.now = room.now
                    source.select("u1")
                    source.pull(server)
                    source.startExternalWorkout().also { source.sync(server) }
                }
            }
            runBlocking {
                room.select("u1")
                room.pull(server)
                room.store.refreshEngine()
            }
            val shown = mutableStateOf(room.store)
            compose.setContent { LoggerBinding(shown.value).let { LoggerScreen(it, it, say = {}, onFinish = {}) } }

            compose.onNodeWithText("Free workout").assertIsDisplayed()
            compose.onNodeWithText("What are you lifting?").assertIsDisplayed()
            compose.onNodeWithText("What are you starting with?").assertDoesNotExist()
            compose.onNodeWithText("Build my routine →").assertDoesNotExist()
            compose.onNodeWithText("Bench Press").performScrollTo().performClick()
            compose.onNodeWithText("Log set").performClick()
            compose.waitForIdle()
            val sets = room.store.workout.sets.toList()
            val restored = room.freshStore()
            val connectingRestored = compose.runOnIdle { scope.async {
                restored.connect(room.account())
                shown.value = restored
            } }
            compose.waitUntil(10_000) { compose.runOnIdle { connectingRestored.isCompleted } }
            runBlocking { connectingRestored.await() }
            compose.waitForIdle()

            compose.onNodeWithText("Free workout").assertIsDisplayed()
            compose.onNodeWithText("Bench Press").assertIsDisplayed()
            compose.runOnIdle {
                assertEquals(external, restored.workout.session)
                assertEquals("bench-press", restored.workout.exerciseId)
                assertEquals(sets, restored.workout.sets)
                assertEquals(listOf("bench-press"), restored.workout.order)
                assertEquals(emptyList<Routine>(), room.training.program())
                assertEquals(listOf("gym_set_logged" to emptyMap<String, String>()), events)
                assertEquals(emptyList<String>(), failures)
            }
        } } finally { scope.cancel() }
    }

    @Test
    fun anOrdinaryWalkSaysNothingAndClearsThePreviousMessage() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val said = mutableListOf<String?>("Previous message")
        try { logger(scope, say = { said += it }).use { room ->
            val next = compose.onAllNodes(hasText("Bench Press") and hasClickAction()).onFirst()
                .fetchSemanticsNode().config.getOrNull(SemanticsActions.CustomActions).orEmpty()
                .single { it.label == "Next movement" }.action
            compose.runOnUiThread { assertTrue(next()) }
            compose.waitForIdle()

            assertEquals(listOf("Previous message", null), said)
            assertEquals("barbell-row", room.store.workout.exerciseId)
        } } finally { scope.cancel() }
    }

    @Test
    fun loggingAboveEveryTargetWalksAndFinishesWithoutChangingTheRoutine() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val events = mutableListOf<Pair<String, Map<String, String>>>()
        val failures = mutableListOf<String>()
        val said = mutableListOf<String?>()
        val telemetry = object : Telemetry {
            override fun event(name: String, properties: Map<String, String>) { events += name to properties }
            override fun failure(operation: String, error: Throwable, properties: Map<String, String>) { failures += operation }
        }
        try { EngineRoomFixture(tmp.newFolder(), scope, telemetry = telemetry).use { room ->
            room.now = System.currentTimeMillis()
            val routine = runBlocking {
                room.select(null)
                val saved = (room.store.routines.saveRoutine(RoutineDraft(name = "Push and pull")
                    .adding("bench-press").targeting("bench-press", listOf(SetTarget(5, 60.0)))
                    .adding("barbell-row").targeting("barbell-row", listOf(SetTarget(5, 40.0)))
                    .adding("overhead-press").targeting("overhead-press", listOf(SetTarget(5, 20.0))).capturingMovements(room.store.routines.catalog)) as GymResult.Ok).value
                room.store.workout.start(saved.id)
                room.store.workout.choose("bench-press")
                room.training.routine(saved.id)!!
            }
            events.clear()
            room.store.observeEngine()
            var finished: FinishOutcome? = null
            compose.setContent {
                LoggerBinding(room.store).let { logger -> LoggerScreen(logger, logger, say = { said += it },
                    onFinish = { scope.launch { finished = room.store.workout.finish() } }) }
            }

            listOf("bench-press", "barbell-row", "overhead-press").forEachIndexed { index, movement ->
                compose.runOnIdle { assertEquals(movement, room.store.workout.exerciseId) }
                compose.onNode(hasText("+2.5") and hasClickAction()).performClick()
                compose.onNodeWithText("Log set").performClick()
                compose.waitForIdle()
                if (index < 2) {
                    val next = compose.onNode(hasContentDescription("Exercise ${index + 1} of 3")).fetchSemanticsNode()
                        .config[SemanticsActions.CustomActions].single { it.label == "Next movement" }
                    compose.runOnIdle { next.action() }
                    compose.waitForIdle()
                }
                compose.onAllNodes(isDialog()).assertCountEquals(0)
                compose.runOnIdle { assertEquals(routine, room.training.routine(routine.id)) }
            }
            compose.onNodeWithText("Finish").performClick()
            compose.waitForIdle()

            compose.runOnIdle {
                assertTrue(finished is FinishOutcome.Closed)
                assertEquals(listOf(Triple("bench-press", 62.5, 5), Triple("barbell-row", 42.5, 5),
                    Triple("overhead-press", 22.5, 5)),
                    (finished as FinishOutcome.Closed).detail.sets.map { Triple(it.exerciseId, it.weightKg, it.reps) })
                assertEquals(routine, room.training.routine(routine.id))
                assertEquals(routine.revision, room.training.routine(routine.id)?.revision)
                assertNull(room.store.workout.session)
                assertEquals(List(5) { null }, said)
                assertEquals(listOf("gym_set_logged" to emptyMap<String, String>(), "gym_set_logged" to emptyMap(),
                    "gym_set_logged" to emptyMap(), "gym_session_finished" to emptyMap()), events)
                assertEquals(emptyList<String>(), failures)
            }
            compose.onAllNodes(isDialog()).assertCountEquals(0)
        } } finally { scope.cancel() }
    }

    // The rack fixture: Lower A, whose back squat is the ramp 60 × 5 · 80 × 5 · 90 × 3 · 100 × 1 ·
    // 80 × 5, with the first two sets landed as planned. Signed out, so the plan is the routine the
    // device holds, every set is on this device, and nothing here depends on a server.
    private fun rack(scope: CoroutineScope): EngineRoomFixture {
        val room = EngineRoomFixture(tmp.newFolder(), scope)
        room.now = System.currentTimeMillis()
        runBlocking {
            room.select(null)
            val lowerA = (room.store.routines.saveRoutine(
                RoutineDraft(name = "Lower A")
                    .adding("back-squat")
                    .targeting("back-squat", listOf(
                        SetTarget(5, 60.0), SetTarget(5, 80.0), SetTarget(3, 90.0), SetTarget(1, 100.0), SetTarget(5, 80.0))).capturingMovements(room.store.routines.catalog)
            ) as GymResult.Ok).value
            room.store.workout.start(lowerA.id)
            room.store.workout.choose("back-squat")
            room.store.workout.logSet(60.0, 5)
            room.store.workout.logSet(80.0, 5)
        }
        room.store.observeEngine()
        compose.setContent {
            LoggerBinding(room.store).let { LoggerScreen(it, it, say = {}, onFinish = {}) }
        }
        return room
    }

    // The ledger's rows top to bottom, each as what it says to TalkBack and whether it is a door. The ledger is a lazy
    // list whose window holds the rows that fit, so it is read by scrolling it through every row.
    private fun ledger(): List<Pair<String, Boolean>> {
        val list = compose.onNodeWithTag("Set ledger")
        val rows = sortedMapOf<Int, Pair<String, Boolean>>()
        var at = 0
        while (runCatching { list.performScrollToIndex(at) }.isSuccess) {
            compose.onAllNodes(SemanticsMatcher("a ledger row") { node ->
                node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
                    .any { Regex("^Set \\d+, .*").matches(it) }
            }).fetchSemanticsNodes().forEach { node ->
                val said = node.config[SemanticsProperties.ContentDescription].first()
                rows[said.removePrefix("Set ").substringBefore(",").toInt()] = said to (SemanticsActions.OnClick in node.config)
            }
            at++
        }
        return rows.values.toList()
    }

    private fun place() = compose.onNode(hasContentDescription("Exercise 1 of 3"))

    // The head is pinned above the ledger: a landed set scrolls the rows, never the name, the place or
    // the walk's glyphs off the screen — and the rack under the ledger does not move by a pixel.
    private fun theHeadStandsStillWhenASetLands() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use {
            val rack = compose.onNodeWithText("Log set").assertIsDisplayed().getBoundsInRoot()
            val head = place().assertIsDisplayed().getBoundsInRoot()
            assertTrue("the movement name remains a whole target", head.height >= GymTap.minimum)

            repeat(3) {
                compose.onNodeWithText("Log set").performClick()
                compose.waitForIdle()
            }

            assertEquals("the head did not move", head, place().assertIsDisplayed().getBoundsInRoot())
            assertEquals("the rack did not move", rack, compose.onNodeWithText("Log set").getBoundsInRoot())
            compose.onNodeWithText("Add movement").assertDoesNotExist()
            assertEquals(listOf("Set 1, logged, 20 kg total, 5 reps, on this device" to true,
                "Set 2, logged, 20 kg total, 5 reps, on this device" to true,
                "Set 3, logged, 20 kg total, 5 reps, on this device" to true, "Set 4, current" to false), ledger())
        } } finally { scope.cancel() }
    }

    @Test
    @Config(sdk = [35], qualifiers = "w411dp-h683dp-xhdpi")
    fun theHeadStandsStillWhenASetLandsAtTheEmulatorsFrame() = theHeadStandsStillWhenASetLands()

    @Test
    @Config(sdk = [35], qualifiers = "w360dp-h780dp-xhdpi")
    fun theHeadStandsStillWhenASetLandsOnTheSmallestFrame() = theHeadStandsStillWhenASetLands()

    // A set deleted from its own fix sheet leaves the ledger once its window settles, and the set in
    // hand counts it gone.
    @Test
    fun aSetDeletedFromTheLedgerStaysOffItWhenTheWindowSettles() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, logged = true).use { room ->
            assertEquals(listOf("Set 1, logged, 60 kg total, 5 reps" to true, "Set 2, current" to false), ledger())

            compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 5 reps")).performClick()
            compose.onNodeWithText("Delete set").performClick()
            compose.waitForIdle()

            compose.runOnIdle { assertTrue("the window settled", room.store.held.withheld.isEmpty()) }
            assertEquals(listOf("Set 1, current" to false), ledger())
        } } finally { scope.cancel() }
    }

    // Last time fills the rack; nothing on the screen draws last time itself.
    @Test
    fun lastTimePrefillsTheRackAndDrawsNothingOfItsOwn() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, history = true).use {
            compose.onNode((hasContentDescription("Load, kg total") and hasText("80"))).assertIsDisplayed()
            compose.onNode((hasContentDescription("Reps") and hasText("6"))).assertIsDisplayed()
            compose.onAllNodes(hasText("Last time", substring = true)).assertCountEquals(0)
            compose.onAllNodes(hasContentDescription("Last time", substring = true)).assertCountEquals(0)
            compose.onAllNodes(hasText("80 × 6")).assertCountEquals(0)
        } } finally { scope.cancel() }
    }

    // A last-time read that missed leaves the rack at the bar and says nothing of history.
    @Test
    fun aFailedLastTimeReadLeavesTheRackAtTheBar() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, lastTimeDown = true).use {
            compose.onNode((hasContentDescription("Load, kg total") and hasText("20"))).assertIsDisplayed()
            compose.onNode((hasContentDescription("Reps") and hasText("5"))).assertIsDisplayed()
            compose.onAllNodes(hasText("Last time", substring = true)).assertCountEquals(0)
            compose.onAllNodes(hasText("Didn’t load")).assertCountEquals(0)
        } } finally { scope.cancel() }
    }

    // A set whose send went out and never came back may already be on the log, so its fix is filed
    // behind that send: the row is still a door, and offline the sheet saves at once, the ledger
    // draws the correction, and the set stays on this device until the log answers.
    @Test
    fun aRowMaybeOnTheLogIsADoorWhoseFixSavesOffline() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, logged = true, unanswered = true).use { room ->
            compose.runOnIdle { assertEquals(1, room.store.workout.stalled.size) }
            val row = compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 5 reps, on this device"))
            row.assertIsDisplayed()
            row.assertHasClickAction()

            row.performClick()
            val modal = compose.onNodeWithText("Fix set").assertIsDisplayed().fetchSemanticsNode().root
            compose.onNode(hasContentDescription("Increase Reps") and SemanticsMatcher("in the Fix dialog") { it.root == modal }).performClick()
            compose.onNodeWithText("Save fix").performClick()
            compose.waitForIdle()

            compose.onNodeWithText("Fix set").assertDoesNotExist()
            compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 6 reps, on this device")).assertIsDisplayed()
            compose.runOnIdle {
                assertEquals(listOf(6), room.store.workout.sets.map { it.reps })
                assertEquals(setOf(room.store.workout.sets.single().id), room.store.workout.stalled)
                assertEquals("the correction stands in the replica", room.store.workout.sets,
                    room.training.details().single().sets)
                assertEquals("and waits behind the send that never came back",
                    listOf(Triple("sent", room.store.workout.sets.single().id, 5L), Triple("ready", room.store.workout.sets.single().id, 6L)),
                    room.outbox().map { entry ->
                        val write = entry.member("intent").member("d").arr().single()
                        Triple(entry.member("state").str(), write.member("id").str(), write.member("f").member("reps").arr().first().long())
                    })
            }
        } } finally { scope.cancel() }
    }

    @Test
    fun anInFlightSetShowsTheDeviceMarkerAndOnlyAFailedDeliveryShowsTheBand() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val server = EngineRoomFixture.server()
        try { logger(scope, logged = true, unanswered = true, server = server).use { room ->
            compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 5 reps, on this device")).assertIsDisplayed()
            compose.onAllNodes(hasText("saved on this device only", substring = true)).assertCountEquals(0)
            val failed = compose.runOnIdle {
                scope.async { room.push(Reply.Unreachable); room.store.refreshEngine() }
            }
            compose.waitUntil(10_000) { compose.runOnIdle { failed.isCompleted } }
            runBlocking { failed.await() }
            compose.onNodeWithText("1 set is saved on this device only. It’ll sync when you’re online.").assertIsDisplayed()
            val answered = compose.runOnIdle {
                scope.async { room.push(server); room.store.refreshEngine() }
            }
            compose.waitUntil(10_000) { compose.runOnIdle { answered.isCompleted } }
            runBlocking { answered.await() }
            compose.onAllNodes(hasText("saved on this device only", substring = true)).assertCountEquals(0)
            compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 5 reps, on this device")).assertIsDisplayed()
        } } finally { scope.cancel() }
    }

    @Test
    fun loggingStaysSilentWithLegacyConfirmationEnabled() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val sensations = mutableListOf<HapticFeedbackType>()
        val preferences = GymPreferences(confirmHaptic = true, confirmSound = true)
        try { logger(scope, preferences = preferences, haptics = object : HapticFeedback {
            override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
                sensations += hapticFeedbackType
            }
        }).use { room ->
            compose.onNode(hasContentDescription("Set kind")).assertDoesNotExist()
            compose.onNodeWithText("Kind").assertDoesNotExist()
            compose.onNodeWithText("Log set").performClick()
            compose.runOnIdle {
                assertEquals(listOf(20.0 to 5), room.store.workout.sets.map { it.weightKg to it.reps })
                assertEquals(preferences, room.store.workout.preferences)
                assertEquals(emptyList<HapticFeedbackType>(), sensations)
            }
        } } finally { scope.cancel() }
    }

    // The ledger: what landed recedes and is a door, the set in hand names its target and repeats none
    // of the rack's numbers, the sets after it wait in plain ink — and only a landed row is a door. The
    // rack reads the CURRENT slot.
    @Test
    fun theLedgerDrawsEveryRowAndTheRackReadsTheCurrentOne() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { rack(scope).use {
            compose.onNode((hasContentDescription("Load, kg total") and hasText("90"))).assertIsDisplayed()
            compose.onNode((hasContentDescription("Reps") and hasText("3"))).assertIsDisplayed()
            assertEquals(
                listOf(
                    "Set 1, logged, 60 kg total, 5 reps, on this device" to true,
                    "Set 2, logged, 80 kg total, 5 reps, on this device" to true,
                    "Set 3, current, 90 kg total, 3 reps" to false,
                    "Set 4, planned, 100 kg total, 1 rep" to false,
                    "Set 5, planned, 80 kg total, 5 reps" to false,
                ),
                ledger(),
            )
            compose.onNode(hasContentDescription("Set 3, current, 90 kg total, 3 reps"))
                .assert(hasText("90 kg total × 3"))
                .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Role))
            compose.onNode(hasContentDescription("Set 3, current", substring = true)).assert(hasText("3"))
            compose.onAllNodes(hasText("Set 3")).assertCountEquals(0)

            compose.onNodeWithText("Log set").performClick()
            compose.waitForIdle()
            compose.onNode((hasContentDescription("Load, kg total") and hasText("100"))).assertIsDisplayed()
            compose.onNode((hasContentDescription("Reps") and hasText("1"))).assertIsDisplayed()
            assertEquals(
                listOf(
                    "Set 1, logged, 60 kg total, 5 reps, on this device" to true,
                    "Set 2, logged, 80 kg total, 5 reps, on this device" to true,
                    "Set 3, logged, 90 kg total, 3 reps, on this device" to true,
                    "Set 4, current, 100 kg total, 1 rep" to false,
                    "Set 5, planned, 80 kg total, 5 reps" to false,
                ),
                ledger(),
            )
            compose.onNode(hasContentDescription("Set 4, current, 100 kg total, 1 rep")).assertIsDisplayed()
        } } finally { scope.cancel() }
    }

    // A set logged past the plan is a plain logged row, and the set in hand counts on past the plan
    // with no target — the log is right where it and the plan disagree.
    @Test
    fun aSetLoggedPastThePlanLeavesTheSetInHandWithNoTarget() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { rack(scope).use {
            repeat(4) {
                compose.onNodeWithText("Log set").performClick()
                compose.waitForIdle()
            }

            compose.onAllNodes(hasText("target ", substring = true)).assertCountEquals(0)
            assertEquals(
                listOf(
                    "Set 1, logged, 60 kg total, 5 reps, on this device" to true,
                    "Set 2, logged, 80 kg total, 5 reps, on this device" to true,
                    "Set 3, logged, 90 kg total, 3 reps, on this device" to true,
                    "Set 4, logged, 100 kg total, 1 rep, on this device" to true,
                    "Set 5, logged, 80 kg total, 5 reps, on this device" to true,
                    "Set 6, logged, 80 kg total, 5 reps, on this device" to true,
                    "Set 7, current" to false,
                ),
                ledger(),
            )
            compose.onNode(hasContentDescription("Set 7, current")).assertIsDisplayed()
        } } finally { scope.cancel() }
    }

    // A landed row is the drawn, named door to the fix.
    @Test
    fun aLoggedRowOpensTheFixSheet() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, logged = true).use {
            val row = compose.onNode(hasContentDescription("Set 1, logged, 60 kg total, 5 reps"))
            row.assertIsDisplayed()
            row.assertHasClickAction()
            row.assert(hasText("1") and hasText("60 kg total × 5"))
            assertTrue("the row is a whole touch target", row.getBoundsInRoot().height >= GymTap.minimum)
            row.performClick()
            compose.onNodeWithText("Fix set").assertIsDisplayed()
        } } finally { scope.cancel() }
    }

    // Fix set names the row it opened from by the rack's count, never by the number the log gave the set.
    @Test
    fun fixSetIsTitledByTheRacksCountOnceAnEarlierSetIsDeleted() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, loggedTwice = true).use { room ->
            val (first, second) = room.store.workout.todaySets.sortedBy { it.completedAtMs }
            assertEquals(listOf(1, 2), listOf(first.setNumber, second.setNumber))
            runBlocking { assertNull(room.store.deletions.delete(Deletion.Set(room.store.workout.session!!.id, first))) }

            compose.onNode(hasContentDescription("Set 1, logged, 65 kg total, 5 reps")).performClick()
            compose.onNodeWithText("Bench Press · 1").assertIsDisplayed()
        } } finally { scope.cancel() }
    }

    // The elapsed clock and the target are distinct, without a reset action.
    @Test
    fun aLandedSetShowsBothQuietClocksWithoutAResetAction() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope, logged = true).use {
            compose.onNodeWithText("Rest").assertDoesNotExist()
            compose.onNode(hasContentDescription("Workout time,", substring = true)).assertIsDisplayed()
            compose.onNode(hasContentDescription("Since last set,", substring = true)).assertIsDisplayed()
            compose.onNodeWithText("Rest target").assertDoesNotExist()
            compose.onNode(hasContentDescription("clear the rest", substring = true)).assertDoesNotExist()
        } } finally { scope.cancel() }
    }

    // The ladder's four labels come from the golden by weight band; nothing here is a fixed ±1/±5.
    // And the pills are equal: none of the four is the small one any more.
    @Test
    fun theLadderLabelsComeFromTheGoldenAndThePillsAreEqual() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use {
            val atTheBar = Ladder.labels(20.0).map { it.spelled() }
            val widths = atTheBar.map { label ->
                compose.onNode(hasText(label) and hasClickAction()).assertIsDisplayed().getBoundsInRoot().width
            }
            assertEquals("four equal pills, and they are $widths", 1, widths.toSet().size)

            compose.onNode(hasText("+2.5") and hasClickAction()).performClick()
            compose.onNode((hasContentDescription("Load, kg total") and hasText("22.5"))).assertIsDisplayed()
            Ladder.labels(22.5).map { it.spelled() }.forEach { label ->
                compose.onNode(hasText(label) and hasClickAction()).assertIsDisplayed()
            }
        } } finally { scope.cancel() }
    }

    // The set in hand is named once, by its ledger row; a free session draws no target and no
    // `no target`.
    @Test
    fun theSetInHandIsNamedOnceAndAFreeSessionHasNoTarget() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use {
            assertEquals(listOf("Set 1, current" to false), ledger())
            compose.onNode(hasContentDescription("Set 1, current")).assert(hasText("1"))
            compose.onAllNodes(hasText("Set 1")).assertCountEquals(0)
            compose.onAllNodes(hasText("SET 1")).assertCountEquals(0)
            compose.onAllNodes(hasText("no target")).assertCountEquals(0)
            compose.onAllNodes(hasText("target ", substring = true)).assertCountEquals(0)
        } } finally { scope.cancel() }
    }

    // The primary says its verb and nothing else — the two numerals stand directly above it.
    @Test
    fun theLogButtonEchoesNothing() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        try { logger(scope).use {
            compose.onNodeWithText("Log set").assertIsDisplayed().assertHasClickAction()
            compose.onAllNodes(hasText("Log set  ·  ", substring = true)).assertCountEquals(0)
            compose.onNodeWithText("Add movement").assertDoesNotExist()
            compose.onNode(hasContentDescription("Gym settings")).assertDoesNotExist()
            compose.onNodeWithText("Finish").assertIsDisplayed().assertHasClickAction()
            compose.onNode(hasContentDescription("Decrease Reps")).assertHasClickAction()
            compose.onNode(hasContentDescription("Increase Reps")).assertHasClickAction()
            compose.onNode((hasContentDescription("Reps") and hasText("5"))).assertIsDisplayed().assertHasClickAction()
        } } finally { scope.cancel() }
    }
}
