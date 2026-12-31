package works.windmill.app.outside

import android.app.KeyguardManager
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.service.quicksettings.Tile
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runEmptyComposeUiTest
import androidx.savedstate.savedState
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowTileService
import works.windmill.app.MainActivity
import works.windmill.app.WindmillApplication
import works.windmill.gym.GymWay
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Outcome
import works.windmill.gym.workout.Workout
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo

// The app itself, opened and used from outside it.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class, ExperimentalCoroutinesApi::class)
class WaysInTest {
    private val app = RuntimeEnvironment.getApplication() as WindmillApplication
    private val workout: Workout? get() = app.gym.gym?.workouts?.open

    private fun ComposeUiTest.begin(intent: Intent, kept: Bundle? = null): ActivityController<MainActivity> {
        val start = Robolectric.buildActivity(MainActivity::class.java, intent)
        val phone = if (kept == null) start.setup() else start.setup(kept)
        waitUntilSo { app.remembered.firstPage != null }
        waitForIdle()

        return phone
    }

    private fun ComposeUiTest.waitFor(words: String) =
        waitFor(hasText(words, substring = true) or hasContentDescription(words, substring = true))

    // The main thread goes on meanwhile, as on a phone: what is asked may wait for what the app has begun there.
    private fun <Answer> ComposeUiTest.answered(ask: suspend () -> Answer): Answer {
        val asked = app.scope.async { ask() }
        waitUntilSo { asked.isCompleted }

        return asked.getCompleted()
    }

    // Answers the workout.
    private suspend fun start(routine: String? = null): String {
        app.gym.readOnce()

        return (checkNotNull(app.gym.gym?.workouts).work.store.start(routine) as Outcome.Made).workout
    }

    @Test
    fun `a way from outside skips the introduction, is followed once, and only through our own door`() = runEmptyComposeUiTest {
        val routines = Way.InGym(GymWay.Routines).intent(app)
        val phone = begin(routines)
        waitFor("New routine")
        assertEquals("Gym", app.remembered.firstPage.toString().substringAfter("room=").trim(')'))

        // Then the person is elsewhere, and the activity is made anew over its first intent.
        phone.newIntent(Way.WriteTonight.intent(app))
        waitFor("Write")
        val kept = Bundle()
        phone.pause().stop().saveInstanceState(kept).destroy()
        val again = begin(routines, kept)
        waitFor("Write")
        assertEquals(emptyList<Any>(), onAllNodes(hasContentDescription("New routine")).fetchSemanticsNodes())
        again.close()

        val old = Intent(routines).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        val elsewhere = Intent(routines).setComponent(ComponentName(app, MainActivity::class.java))
        assertEquals(listOf(null, null), listOf(Way.asked(old, null), Way.asked(elsewhere, null)))
    }

    @Test
    fun `a way that is not followed yet goes with the activity that is made anew, but for one that is gone from the app`() {
        val ways = listOf(Way.WriteTonight, Way.InGym(GymWay.OpenWorkout("workout")), Way.InGym(GymWay.Start("legs")), Way.InGym(GymWay.Routines))

        val kept = ways.map { way -> Way.kept(Bundle().also { Way.keep(way, it) }) }
        assertEquals(ways, kept)
        assertEquals(ways, ways.map { Way.asked(it.intent(app), null) })

        val older = savedState { putSavedState("way", savedState { putString("type", "attic") }) }
        assertNull(Way.kept(older))
    }

    @Test
    fun `the right to notify is asked for in the first workout, and not again once it was declined`() = runEmptyComposeUiTest {
        val question = "Show this workout on the lock screen?"
        fun isAsked() = onAllNodes(hasText(question)).fetchSemanticsNodes().isNotEmpty()

        val phone = begin(Way.InGym(GymWay.Routines).intent(app))
        waitFor("New routine")
        assertEquals(false, isAsked())

        val first = answered { start() }
        phone.newIntent(Way.InGym(GymWay.OpenWorkout(first)).intent(app))
        waitFor(question)
        waitUntilSo { !app.notice.asksIn("another workout") }
        onNode(hasContentDescription("Close")).performClick()
        waitUntilSo { !isAsked() }

        val second = answered {
            checkNotNull(app.gym.gym?.workouts).work.store.finish(first)
            start()
        }
        phone.newIntent(Way.InGym(GymWay.OpenWorkout(second)).intent(app))
        waitFor("Add movement")
        assertEquals(false, isAsked())
        phone.close()
    }

    @Test
    fun `the open workout comes in front of whatever page the app was left on`() = runEmptyComposeUiTest {
        val phone = begin(Way.WriteTonight.intent(app))
        waitFor("Write")
        val id = answered { start() }

        phone.newIntent(Way.InGym(GymWay.OpenWorkout(id)).intent(app))
        waitFor("Add movement")
        phone.close()
    }

    @Test
    fun `a workout begins though the app is reading the gym again`() = runEmptyComposeUiTest {
        answered { app.gym.readOnce() }
        val reading = app.scope.launch(start = CoroutineStart.UNDISPATCHED) { app.gym.readAgain() }
        assertEquals(true, reading.isActive)

        val id = answered { start() }
        assertEquals(id, workout?.id)
    }

    // Whether a locked phone shows notifications, and all of them.
    private fun locks(isShown: Boolean, isWhole: Boolean) {
        shadowOf(app.getSystemService(KeyguardManager::class.java)).setIsDeviceSecure(true)
        Settings.Secure.putInt(app.contentResolver, "lock_screen_show_notifications", if (isShown) 1 else 0)
        Settings.Secure.putInt(app.contentResolver, "lock_screen_allow_private_notifications", if (isWhole) 1 else 0)
    }

    @Test
    fun `a phone counts as one that hides sets unless it is known to show them`() {
        assertEquals(false, app.outside.hidesSets)

        shadowOf(app.getSystemService(KeyguardManager::class.java)).setIsDeviceSecure(true)
        assertEquals(true, app.outside.hidesSets)

        val hides = listOf(false to false, false to true, true to false, true to true).map { (isShown, isWhole) ->
            locks(isShown, isWhole)
            app.outside.hidesSets
        }
        assertEquals(listOf(true, true, true, false), hides)
    }

    @Test
    fun `the tile logs on a locked phone that shows sets, and one that hides them is unlocked first`() = runEmptyComposeUiTest {
        val tile = Robolectric.buildService(WorkoutTile::class.java).create().get()
        val lock = Shadow.extract<ShadowTileService>(tile)

        fun drawn(): List<Any?> {
            tile.onStartListening()
            waitUntilSo { app.outside.tileFace?.run { label == tile.qsTile.label && subtitle == tile.qsTile.subtitle } == true }

            return tile.qsTile.run { listOf(label, subtitle, state) }
        }

        assertEquals(listOf("Start workout", null, Tile.STATE_INACTIVE), drawn())

        locks(isShown = true, isWhole = true)
        answered {
            val routine = checkNotNull(app.gym.newRoutineId())
            val squats = PlanLine("back-squat", List(3) { SetTarget(reps = 5, loadKg = 80.0) })
            app.gym.save(RoutineSave(null, routine, "Big day", listOf(squats), emptyList()))
            start(routine)
        }
        assertEquals(listOf("Log set", "80 × 5", Tile.STATE_ACTIVE), drawn())

        // Another set waits by now than the one that was drawn, and it was never seen.
        lock.setLocked(true)
        tile.qsTile.subtitle = "70 × 5"
        tile.onClick()
        waitUntilSo { tile.qsTile.subtitle == "80 × 5" }
        assertEquals(0, workout?.countOfSets)

        tile.onClick()
        waitUntilSo { workout?.countOfSets == 1 }
        assertEquals(true, tile.isLocked)

        locks(isShown = true, isWhole = false)
        assertEquals(listOf("Log set", "Big day", Tile.STATE_ACTIVE), drawn())
        tile.onClick()
        waitUntilSo { !tile.isLocked }
    }

    @Test
    fun `the receiver of the system's own broadcast ends the notification for this workout`() = runEmptyComposeUiTest {
        val id = answered { start() }
        val manager = app.getSystemService(NotificationManager::class.java)
        val shown = shadowOf(manager).allNotifications.single()

        shown.deleteIntent.send()
        waitUntilSo { app.notice.isOffIn(id) }
        assertEquals(id, workout?.id)
    }
}
