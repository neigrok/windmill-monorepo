package works.windmill.app

import android.content.Intent
import android.app.KeyguardManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.activity.compose.setContent
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.unit.Density
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers
import works.windmill.gym.presentation.Session
import works.windmill.gym.presentation.TrainingSet
import works.windmill.gym.store.WorkoutControls
import androidx.test.core.app.ActivityScenario
import works.windmill.platform.telemetry.Telemetry

private fun ComposeTestRule.assertSignedOutEmptyGymOpensRoutines() {
    val heading = hasText("Routines") and SemanticsMatcher.expectValue(SemanticsProperties.Heading, Unit)
    try { waitUntil(10_000) { onAllNodes(heading, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() } }
    catch (failure: Throwable) { throw AssertionError(onRoot(useUnmergedTree = true).printToString(), failure) }
    onNode(heading, useUnmergedTree = true).assertIsDisplayed()
    onNodeWithContentDescription("New routine").assertIsDisplayed()
    onNodeWithContentDescription("Your account").assertIsDisplayed()
    val store = (RuntimeEnvironment.getApplication() as WindmillApplication).gym.store
    waitUntil(10_000) { runOnIdle { store.initialGymEmpty == true } }
    runOnIdle { assertNull(store.coach.selectedChatId) }
    onNode(heading, useUnmergedTree = true).assertIsDisplayed()
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi", application = WindmillApplication::class)
class OnboardingFlowTests {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun firstLaunchShowsFourScreensThenOpensGym() {
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithText("Map what you’re learning.").assertIsDisplayed()
        compose.onNodeWithText("On the web").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithText("A page a night.").assertIsDisplayed()
        compose.onNodeWithText("On the web").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithText("Log the set.").assertIsDisplayed()
        compose.onNodeWithText("In this app").assertIsDisplayed()
        compose.onNodeWithText("Skip").assertDoesNotExist()
        compose.onNodeWithText("Get started").performClick()
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
        compose.assertSignedOutEmptyGymOpensRoutines()
    }

    @Test
    fun skipOpensGymAndColdActivityEntryDoesNotShowItAgain() {
        compose.onNodeWithText("Skip").performClick()
        compose.assertSignedOutEmptyGymOpensRoutines()
        compose.runOnIdle {
            assertFalse((compose.activity.application as WindmillApplication).onboardingLaunch
                .presents(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)))
        }
        compose.activityRule.scenario.recreate()
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
        compose.assertSignedOutEmptyGymOpensRoutines()
    }

    @Test
    fun aboutWindmillReplaysFromYouAndDoneRestoresTheAccountSheet() {
        compose.onNodeWithText("Skip").performClick()
        compose.onNodeWithContentDescription("Your account").performClick()
        compose.onNodeWithText("About Windmill").assertIsDisplayed().performClick()
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
        compose.onNodeWithText("Skip").assertDoesNotExist()
        compose.onNodeWithText("Back").assertIsDisplayed()
        repeat(3) { compose.onNodeWithText("Next").performClick() }
        compose.onNodeWithText("Done").assertIsDisplayed().performClick()
        compose.onNodeWithText("You").assertIsDisplayed()
        compose.onNodeWithText("About Windmill").assertIsDisplayed()
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
    }

    @Test
    fun replayBackClosesToYouAndKeepsTheGymNavigation() {
        compose.onNodeWithText("Skip").performClick()
        compose.onNodeWithText("The log", useUnmergedTree = true).performClick()
        compose.onNodeWithContentDescription("Your account").performClick()
        compose.onNodeWithText("About Windmill").performClick()
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.onNodeWithText("You").assertIsDisplayed()
        compose.onNodeWithText("About Windmill").assertIsDisplayed()
        compose.runOnIdle {
            val dialog = org.robolectric.shadows.ShadowDialog.getLatestDialog() as androidx.activity.ComponentDialog
            dialog.onBackPressedDispatcher.onBackPressed()
        }
        compose.onNodeWithText("You").assertDoesNotExist()
        compose.onNode(hasText("The log") and SemanticsMatcher.expectValue(SemanticsProperties.Heading, Unit), useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithContentDescription("New routine").assertDoesNotExist()
    }

    @Test
    fun systemBackReturnsAPageAndFirstPageDefersToTheActivity() {
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithText("Map what you’re learning.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.runOnIdle {
            assertTrue(compose.activity.onBackPressedDispatcher.hasEnabledCallbacks())
            compose.activity.onBackPressedDispatcher.onBackPressed()
            assertFalse(compose.activity.isFinishing)
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
        compose.runOnIdle {
            assertFalse(compose.activity.onBackPressedDispatcher.hasEnabledCallbacks())
            var reachedActivity = false
            val fallback = object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() { reachedActivity = true }
            }
            compose.activity.onBackPressedDispatcher.addCallback(fallback)
            compose.activity.onBackPressedDispatcher.onBackPressed()
            fallback.remove()
            assertTrue(reachedActivity)
        }
    }

    @Test
    fun committedPredictiveBackReturnsToThePreviousPage() {
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.runOnIdle {
            compose.activity.onBackPressedDispatcher.dispatchOnBackStarted(BackEventCompat(0f, 200f, 0f, BackEventCompat.EDGE_LEFT))
            compose.activity.onBackPressedDispatcher.dispatchOnBackProgressed(BackEventCompat(80f, 200f, .4f, BackEventCompat.EDGE_LEFT))
            compose.activity.onBackPressedDispatcher.onBackPressed()
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
    }

    @Test
    fun canceledPredictiveBackKeepsTheCurrentPage() {
        compose.onNodeWithText("Next").performClick()
        compose.runOnIdle {
            compose.activity.onBackPressedDispatcher.dispatchOnBackStarted(BackEventCompat(0f, 200f, 0f, BackEventCompat.EDGE_LEFT))
            compose.activity.onBackPressedDispatcher.dispatchOnBackProgressed(BackEventCompat(80f, 200f, .4f, BackEventCompat.EDGE_LEFT))
        }
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.dispatchOnBackCancelled() }
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.onNodeWithText("Map what you’re learning.").assertIsDisplayed()
    }

    @Test
    fun recreationKeepsTheIntroductionAndSettledPage() {
        repeat(2) { compose.onNodeWithText("Next").performClick() }
        compose.onNodeWithText("A page a night.").assertIsDisplayed()
        compose.activityRule.scenario.recreate()
        compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
        compose.onNodeWithText("A page a night.").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithText("Get started").assertIsDisplayed()
    }

    @Test
    fun incomingExternalIntentClosesReplayAndReturnsToGym() {
        val originalIntent = compose.activity.intent
        try {
            compose.onNodeWithText("Skip").performClick()
            compose.onNodeWithContentDescription("Your account").performClick()
            compose.onNodeWithText("About Windmill").performClick()
            compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
            val prefs = compose.activity.getSharedPreferences(OnboardingLaunch.preferencesName, 0)
            assertEquals(mapOf("presented" to true), prefs.all)
            compose.runOnIdle {
                androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().callActivityOnNewIntent(
                    compose.activity, Intent(Intent.ACTION_VIEW, Uri.parse("windmill://workout"))
                        .setClass(compose.activity, MainActivity::class.java))
            }
            compose.onNodeWithTag("onboarding").assertDoesNotExist()
            compose.onNodeWithText("You").assertDoesNotExist()
            compose.assertSignedOutEmptyGymOpensRoutines()
            assertEquals(mapOf("presented" to true), prefs.all)
        } finally {
            compose.runOnUiThread { compose.activity.intent = originalIntent }
        }
    }

    @Test
    fun mainIntentWithoutLauncherCategoryClosesReplay() {
        val originalIntent = compose.activity.intent
        try {
            compose.onNodeWithText("Skip").performClick()
            compose.onNodeWithContentDescription("Your account").performClick()
            compose.onNodeWithText("About Windmill").performClick()
            compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
            compose.runOnIdle {
                androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().callActivityOnNewIntent(
                    compose.activity, Intent(Intent.ACTION_MAIN).setClass(compose.activity, MainActivity::class.java))
            }
            compose.onNodeWithTag("onboarding").assertDoesNotExist()
            compose.assertSignedOutEmptyGymOpensRoutines()
        } finally {
            compose.runOnUiThread { compose.activity.intent = originalIntent }
        }
    }

    @Test
    fun accessibilityExposesOnePictureAndAnAdjustablePageControlInReadingOrder() {
        compose.onNodeWithContentDescription("Windmill").assertExists()
        compose.onNodeWithText("Next").performClick()
        val expected = listOf(
            compose.onNodeWithText("Skip") to 0f,
            compose.onNodeWithText("ROADMAP") to 1f,
            compose.onNodeWithText("Map what you’re learning.") to 2f,
            compose.onNodeWithText("Plant a goal as a tree of steps. Each one you finish opens the next, and you watch it grow.") to 3f,
            compose.onNodeWithText("On the web") to 4f,
            compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.") to 5f,
            compose.onNodeWithContentDescription("Page 2 of 4") to 6f,
            compose.onNodeWithText("Next") to 7f,
        )
        expected.forEach { (node, index) ->
            assertEquals(index, node.fetchSemanticsNode().config[SemanticsProperties.TraversalIndex])
        }
        val picture = compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").fetchSemanticsNode()
        assertEquals(emptyList<Any>(), picture.children)
        compose.onNodeWithContentDescription("Page 2 of 4").performSemanticsAction(SemanticsActions.SetProgress) { it(2f) }
        compose.onNodeWithText("A page a night.").assertIsDisplayed()
        compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi", application = WindmillApplication::class)
class OnboardingEntryTests {
    @get:Rule val compose = createEmptyComposeRule()

    @Test
    fun aPlainLaunchPresentsTheIntroductionAndCommitsTheMark() {
        val runtime = RuntimeEnvironment.getApplication() as WindmillApplication
        val prefs = runtime.getSharedPreferences(OnboardingLaunch.preferencesName, 0)
        assertEquals(emptyMap<String, Any>(), prefs.all)
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            .setClass(runtime, MainActivity::class.java)
        ActivityScenario.launch<MainActivity>(intent).use {
            compose.onNodeWithTag("onboarding").assertIsDisplayed()
            compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
            assertEquals(mapOf("presented" to true), prefs.all)
        }
    }

    @Test
    fun aDoorOpensWithoutTheIntroductionAndTheNextPlainLaunchPresentsIt() {
        val runtime = RuntimeEnvironment.getApplication() as WindmillApplication
        val prefs = runtime.getSharedPreferences(OnboardingLaunch.preferencesName, 0)
        assertEquals(emptyMap<String, Any>(), prefs.all)
        for (door in listOf(Intent(Intent.ACTION_VIEW, Uri.parse("windmill://workout")), Intent(Intent.ACTION_MAIN))) {
            ActivityScenario.launch<MainActivity>(door.setClass(runtime, MainActivity::class.java)).use {
                compose.onNodeWithTag("onboarding").assertDoesNotExist()
                compose.assertSignedOutEmptyGymOpensRoutines()
                assertEquals(emptyMap<String, Any>(), prefs.all)
            }
        }
        val plain = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setClass(runtime, MainActivity::class.java)
        ActivityScenario.launch<MainActivity>(plain).use {
            compose.onNodeWithTag("onboarding").assertIsDisplayed()
            compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
            assertEquals(mapOf("presented" to true), prefs.all)
        }
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi", application = WindmillApplication::class)
class OnboardingExistingDataTests {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun aPhoneHoldingAWorkoutIsPresentedTheIntroductionAndKeepsTheWorkout() {
        val context = RuntimeEnvironment.getApplication()
        context.deleteSharedPreferences(OnboardingLaunch.preferencesName)
        val file = File(context.filesDir, WorkoutControls.fileName)
        val workout = Session("retained-workout", startedAtMs = 10L)
        val sets = listOf(TrainingSet("retained-set", "squat", weightKg = 100.0, reps = 5, completedAtMs = 15L))
        WorkoutControls(file, deviceOwner = "other").apply { hold(workout); store(sets.single(), workout.id) }
        val runtime = RuntimeEnvironment.getApplication() as WindmillApplication
        var introduction by mutableStateOf(OnboardingLaunch(context, runtime.telemetry)
            .presents(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)))
        assertTrue(introduction)
        compose.runOnUiThread { compose.activity.setContent { Root(runtime, introduction, onIntroductionExit = { introduction = false }) } }
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
        compose.onNodeWithText("Skip").performClick()
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
        compose.assertSignedOutEmptyGymOpensRoutines()
        assertEquals(sets, WorkoutControls(file, deviceOwner = "other").sets(workout.id))
    }

    @Test
    fun largestFontKeepsThePrimaryVisibleAndAllowsWordsToScroll() {
        val runtime = RuntimeEnvironment.getApplication() as WindmillApplication
        compose.runOnUiThread { compose.activity.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f)) {
                Root(runtime, introduction = true, onIntroductionExit = {})
            }
        } }
        compose.onNodeWithText("Next").assertIsDisplayed()
        compose.onNodeWithText("Three ways to grow.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("A skill tree, a journal and a workout log under one roof. You can start without an account.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("A traveller walks a winding path toward a windmill at sunset.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Next").assertIsDisplayed().performClick()
        compose.onNodeWithText("Map what you’re learning.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Plant a goal as a tree of steps. Each one you finish opens the next, and you watch it grow.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("On the web").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Next").assertIsDisplayed().performClick()
        compose.onNodeWithText("A page a night.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("End the day with a line or a page, in your own words.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("On the web").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("A writer at a table, writing by candlelight under the moon.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Next").assertIsDisplayed().performClick()
        compose.onNodeWithText("Log the set.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Two taps a set, and next time your numbers are already there.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("In this app").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("A lifter raises a barbell from the floor at dawn.").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Get started").assertIsDisplayed()
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi", application = WindmillApplication::class)
class OnboardingLifecycleTests {
    @get:Rule val compose = createEmptyComposeRule()
    private val exits = mutableListOf<Map<String, String>>()
    private val telemetry = object : Telemetry {
        override fun event(name: String, properties: Map<String, String>) {
            if (name == "onboarding_exited") exits += properties.toMap()
        }
        override fun failure(operation: String, error: Throwable, properties: Map<String, String>) = Unit
    }

    private fun activity(savedState: Bundle? = null): ActivityController<MainActivity> {
        val runtime = RuntimeEnvironment.getApplication() as WindmillApplication
        ReflectionHelpers.setField(runtime, "telemetry", telemetry)
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            .setClass(runtime, MainActivity::class.java)
        val controller = Robolectric.buildActivity(MainActivity::class.java, intent)
        return if (savedState == null) controller.setup() else controller.setup(savedState)
    }

    @Test
    fun homeThenResumeAndCompleteEmitsOneTerminalExit() {
        val controller = activity()
        try {
            compose.onNodeWithText("Next").performClick()
            controller.pause().stop()
            assertEquals(emptyList<Map<String, String>>(), exits)
            controller.restart().start().resume().visible()
            compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
            repeat(2) { compose.onNodeWithText("Next").performClick() }
            compose.onNodeWithText("Get started").performClick()
            compose.assertSignedOutEmptyGymOpensRoutines()
            assertEquals(listOf(mapOf("state" to "first_launch", "screen" to "gym", "outcome" to "completed")), exits)
        } finally {
            controller.pause().stop().destroy()
        }
        assertEquals(1, exits.size)
    }

    @Test
    fun lockThenResumeAndSkipEmitsOneTerminalExit() {
        val controller = activity()
        val keyguard = shadowOf(controller.get().getSystemService(KeyguardManager::class.java))
        try {
            compose.onNodeWithText("Next").performClick()
            keyguard.setIsDeviceLocked(true)
            controller.pause().stop()
            assertEquals(emptyList<Map<String, String>>(), exits)
            keyguard.setIsDeviceLocked(false)
            controller.restart().start().resume().visible()
            compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
            compose.onNodeWithText("Skip").performClick()
            compose.assertSignedOutEmptyGymOpensRoutines()
            assertEquals(listOf(mapOf("state" to "first_launch", "screen" to "roadmap", "outcome" to "skipped")), exits)
        } finally {
            keyguard.setIsDeviceLocked(false)
            controller.pause().stop().destroy()
        }
        assertEquals(1, exits.size)
    }

    @Test
    fun configurationRecreationPreservesThePageAndDoesNotExitTheFlow() {
        val controller = activity()
        try {
            repeat(2) { compose.onNodeWithText("Next").performClick() }
            compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
            val configuration = Configuration(controller.get().resources.configuration).apply { fontScale = 1.1f }
            controller.configurationChange(configuration).visible()
            compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
            compose.onNodeWithText("A page a night.").assertIsDisplayed()
            assertEquals(emptyList<Map<String, String>>(), exits)
        } finally {
            controller.pause().stop().destroy()
        }
    }

    @Test
    fun savedIntroductionWithoutAProcessTokenCannotOverrideThePersistedFlag() {
        val controller = activity()
        compose.onNodeWithText("Next").performClick()
        val savedState = Bundle()
        controller.saveInstanceState(savedState).pause().stop().destroy()
        assertTrue(savedState.getBoolean("windmill_introduction"))
        savedState.remove("windmill_introduction_process")
        val restored = activity(savedState)
        try {
            compose.onNodeWithTag("onboarding").assertDoesNotExist()
            compose.assertSignedOutEmptyGymOpensRoutines()
        } finally {
            restored.pause().stop().destroy()
        }
    }

    @Test
    fun savedIntroductionFromAnotherProcessCannotOverrideThePersistedFlag() {
        val controller = activity()
        compose.onNodeWithText("Next").performClick()
        val savedState = Bundle()
        controller.saveInstanceState(savedState).pause().stop().destroy()
        assertTrue(savedState.getBoolean("windmill_introduction"))
        savedState.putString("windmill_introduction_process", "another-process")
        val restored = activity(savedState)
        try {
            compose.onNodeWithTag("onboarding").assertDoesNotExist()
            compose.assertSignedOutEmptyGymOpensRoutines()
        } finally {
            restored.pause().stop().destroy()
        }
    }

    @Test
    fun finishingReportsTheCurrentScreenOnceEvenWithRepeatedStops() {
        val controller = activity()
        repeat(2) { compose.onNodeWithText("Next").performClick() }
        compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
        controller.get().finish()
        controller.pause().stop()
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().callActivityOnStop(controller.get())
        controller.destroy()
        assertEquals(listOf(mapOf("state" to "first_launch", "screen" to "journal", "outcome" to "closed")), exits)
    }

    @Test
    fun aDoorDuringTheIntroductionClosesItClearsTheMarkAndTheNextPlainLaunchPresentsItAgain() {
        val controller = activity()
        val prefs = controller.get().getSharedPreferences(OnboardingLaunch.preferencesName, 0)
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        assertEquals(mapOf("presented" to true), prefs.all)
        compose.runOnIdle {
            androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().callActivityOnNewIntent(
                controller.get(), Intent(Intent.ACTION_VIEW, Uri.parse("windmill://workout"))
                    .setClass(controller.get(), MainActivity::class.java))
        }
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
        compose.assertSignedOutEmptyGymOpensRoutines()
        assertEquals(emptyMap<String, Any>(), prefs.all)
        assertEquals(listOf(mapOf("state" to "first_launch", "screen" to "roadmap", "outcome" to "closed")), exits)
        controller.pause().stop().destroy()
        val again = activity()
        try {
            compose.onNodeWithTag("onboarding").assertIsDisplayed()
            compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
            assertEquals(mapOf("presented" to true), prefs.all)
        } finally {
            again.pause().stop().destroy()
        }
    }

    @Test
    fun finishingWithTheReplayOpenReportsItsScreenOnceEvenWithRepeatedStops() {
        val controller = activity()
        compose.onNodeWithText("Skip").performClick()
        compose.onNodeWithContentDescription("Your account").performClick()
        compose.onNodeWithText("About Windmill").performClick()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        controller.get().finish()
        controller.pause().stop()
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().callActivityOnStop(controller.get())
        controller.destroy()
        assertEquals(listOf(
            mapOf("state" to "first_launch", "screen" to "windmill", "outcome" to "skipped"),
            mapOf("state" to "replay", "screen" to "roadmap", "outcome" to "closed"),
        ), exits)
    }
}
