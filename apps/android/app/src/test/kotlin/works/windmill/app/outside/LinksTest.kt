package works.windmill.app.outside

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.runEmptyComposeUiTest
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import org.robolectric.util.ReflectionHelpers
import works.windmill.app.MainActivity
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.PlayedApplication
import works.windmill.app.Windmill
import works.windmill.app.pageField
import works.windmill.app.remembersNothing
import works.windmill.app.shows
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.tap
import works.windmill.app.tapTopmost
import works.windmill.app.type
import works.windmill.gym.GymWay
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Outcome
import works.windmill.pictures.waitUntilSo

// The page that a link opens, over whatever stood there.
@RunWith(RobolectricTestRunner::class)
@Config(application = PlayedApplication::class)
@OptIn(ExperimentalTestApi::class)
class LinksTest {
    private val app = RuntimeEnvironment.getApplication() as PlayedApplication

    // Services that take only a newer app let nothing of this roadmap come, and the app asks for its update the first time.
    private val link = Intent(Intent.ACTION_VIEW, Uri.parse("https://windmill.works/t/t_0123456789abcdef")).setPackage(app.packageName)
    private val closed = "This roadmap can’t be opened"

    private fun ComposeUiTest.begin(intent: Intent, kept: Bundle? = null): ActivityController<MainActivity> {
        val start = Robolectric.buildActivity(MainActivity::class.java, intent)
        val phone = if (kept == null) start.setup() else start.setup(kept)
        waitUntilSo { app.remembered.firstPage != null }
        waitForIdle()

        return phone
    }

    private fun ComposeUiTest.keepWorking() = tap("Keep working on this phone")

    // The system names the sender for as long as the activity hears of the link, and no longer.
    private fun ActivityController<MainActivity>.hear(link: Intent, sender: String?) {
        ReflectionHelpers.setField(Activity::class.java, get(), "mReferrer", sender)
        newIntent(link)
        ReflectionHelpers.setField(Activity::class.java, get(), "mReferrer", null)
    }

    private fun ActivityController<MainActivity>.goBack() = get().onBackPressedDispatcher.onBackPressed()

    // Taps the link where the app stands, and comes back from it.
    private fun ComposeUiTest.lookAtLink(phone: ActivityController<MainActivity>, meanwhile: () -> Unit = {}) {
        phone.hear(link, sender = app.packageName)
        waitUntilSo { shows(closed) }
        meanwhile()
        phone.goBack()
        waitUntilSo { !shows(closed) }
    }

    // Taps the link in another app and goes back there, and Android has not stopped this one yet.
    private fun ComposeUiTest.lookAndLeave(phone: ActivityController<MainActivity>) {
        phone.pause()
        phone.hear(link, sender = "com.android.chrome")
        phone.resume()
        waitUntilSo { shows(closed) }
        keepWorking()
        phone.goBack()
        phone.pause()
    }

    // Answers the workout, which waits for its first set.
    private suspend fun startBigDay(): String {
        app.gym.readOnce()

        val routine = checkNotNull(app.gym.newRoutineId())
        val squats = PlanLine("back-squat", listOf(SetTarget(reps = 5, loadKg = 80.0)))
        app.gym.save(RoutineSave(null, routine, "Big day", listOf(squats), emptyList()))
        return (checkNotNull(app.gym.gym?.workouts).work.store.start(routine) as Outcome.Made).workout
    }

    // The page takes no word before its question about echoes is answered.
    private fun ComposeUiTest.writeTonight(phone: ActivityController<MainActivity>, words: String) {
        tap("Leave off")
        waitUntilSo { phone.get().pageField()?.isEnabled == true }
        runOnIdle { checkNotNull(phone.get().pageField()).setText(words) }
        waitForIdle()
    }

    private fun ActivityController<MainActivity>.tonight() = get().pageField()?.text?.toString()

    private fun ComposeUiTest.nameStep(words: String) {
        val name = hasSetTextAction() and hasContentDescription("Name this step")
        waitUntilSo { onAllNodes(name).fetchSemanticsNodes().isNotEmpty() }
        onNode(name).performTextReplacement(words)
    }

    private fun ComposeUiTest.waitForField(words: String) =
        waitUntilSo { onAllNodes(hasSetTextAction() and hasText(words)).fetchSemanticsNodes().size == 1 }

    @Test
    fun `a page of the journal and a set are there after Back from a link as they were left`() = runEmptyComposeUiTest {
        val phone = begin(Way.WriteTonight.intent(app))
        writeTonight(phone, "Rain all day.")
        lookAtLink(phone) { keepWorking() }
        waitUntilSo { phone.tonight() == "Rain all day." }

        var workout: String? = null
        app.scope.launch { workout = startBigDay() }
        waitUntilSo { workout != null }
        phone.newIntent(Way.InGym(GymWay.OpenWorkout(checkNotNull(workout))).intent(app))
        val load = hasSetTextAction() and hasContentDescription("Load", substring = true)
        waitUntilSo { onAllNodes(load).fetchSemanticsNodes().size == 1 }
        onNode(load).performTextReplacement("82.5")
        lookAtLink(phone)
        waitForField("82.5")
        phone.close()
    }

    @Test
    fun `a half-typed step and a guide are there after Back from a link as they were left`() = runEmptyComposeUiTest {
        val phone = begin(Intent(Intent.ACTION_MAIN))
        tap("Skip")
        tap("Roadmap")
        tap("New roadmap")
        type("Big plan")
        tap("Create")
        waitUntilSo { shows("0 of 1 done") }

        tapTopmost("Big plan")
        tap("Roadmap details")
        tap("Guide")
        tap("Add guide")
        type("Two steps a day.")
        lookAtLink(phone) { keepWorking() }
        waitForField("Two steps a day.")

        tap("Save")
        waitUntilSo { onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty() }
        phone.goBack()
        phone.goBack()
        tap("New step")
        nameStep("Half a st")
        lookAtLink(phone)
        waitForField("Half a st")
        phone.close()
    }

    @Test
    fun `Back from a link of another app leads to that app, and the page is gone once nobody sees it`() = runEmptyComposeUiTest {
        val phone = begin(Way.WriteTonight.intent(app))
        writeTonight(phone, "Rain all day.")

        // Android may stop the app long after a person left it.
        phone.pause()
        phone.hear(link, sender = "com.android.chrome")
        phone.resume()
        waitUntilSo { shows(closed) }
        keepWorking()
        phone.goBack()
        assertEquals(true, shadowOf(phone.get()).isTaskMovedToBack)
        assertEquals(true, shows(closed))

        phone.pause().stop().restart().resume()
        waitUntilSo { phone.tonight() == "Rain all day." }
        assertEquals(false, shows(closed))
        phone.close()
    }

    @Test
    fun `whoever is back before Android has stopped the app finds it as they left it`() = runEmptyComposeUiTest {
        val phone = begin(Way.WriteTonight.intent(app))
        writeTonight(phone, "Rain all day.")

        lookAndLeave(phone)
        phone.resume()
        waitUntilSo { phone.tonight() == "Rain all day." }
        assertEquals(false, shows(closed))
        phone.close()
    }

    @Test
    fun `whoever came back by the same link finds it open after Home`() = runEmptyComposeUiTest {
        val phone = begin(Intent(Intent.ACTION_MAIN))
        lookAndLeave(phone)
        phone.hear(link, sender = "com.android.chrome")
        phone.resume()
        waitUntilSo { shows(closed) }

        phone.pause().stop().restart().resume()
        waitForIdle()
        assertEquals(true, shows(closed))
        phone.close()
    }

    @Test
    fun `a link is this app's own where the system says so, and what the link before it said of its sender is forgotten`() = runEmptyComposeUiTest {
        // Android 14 and later name no sender where it is an app that this one may not see.
        val senders = listOf(null, "https://example.com/", "android-app://com.android.chrome", "android-app://works.windmill.app")
        val ways = senders.map { Way.asked(link, it?.let(Uri::parse)) }
        assertEquals(listOf(true, true, true, false).map { Way.ByLink("${link.data}", isFromOtherApp = it) }, ways)

        val phone = begin(Intent(link).putExtra(Intent.EXTRA_REFERRER, Uri.parse("https://example.com/")))
        waitUntilSo { shows(closed) }
        keepWorking()
        tap("Close")
        waitUntilSo { !shows(closed) }

        lookAtLink(phone)
        assertEquals(false, shadowOf(phone.get()).isTaskMovedToBack)
        phone.close()
    }

    // As after somebody was blocked there.
    @Test
    fun `whoever is done with a link's page is led to where they came from, be it another app or a page of this one`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val pages = Pages(Page.You)
        var leave = {}
        phone.get().setContent { Windmill(pages, remembersNothing(), {}, {}, {}, ofLink = { _, _, onLeave -> leave = onLeave }) }

        for (isFromOtherApp in listOf(false, true)) {
            runOnIdle { pages.open(Page.OfLink("https://windmill.works/t/t_0123456789abcdef", isFromOtherApp)) }
            waitForIdle()
            runOnIdle { leave() }
            waitForIdle()
            assertEquals(isFromOtherApp, shadowOf(phone.get()).isTaskMovedToBack)
        }

        phone.pause().stop()
        waitForIdle()
        assertEquals(listOf<Page>(Page.You), pages.all.toList())
        phone.close()
    }

    @Test
    fun `a sign-in that is given up leaves the page as it was, and an app made anew does not follow the link twice`() = runEmptyComposeUiTest {
        ServicesOnLoopback(emptyList()).use { services ->
            app.services.stores = PlainNetwork(services.origin, lostAnswers = 0)
            val phone = begin(link)
            tap("Sign in")
            waitUntilSo { shows("Continue with email") }
            runOnIdle { ShadowDialog.getLatestDialog().onBackPressed() }
            waitUntilSo { !shows("Continue with email") }
            assertEquals(true, shows(closed))

            tap("Close")
            waitUntilSo { !shows(closed) }
            val kept = Bundle()
            phone.pause().stop().saveInstanceState(kept).destroy()
            val anew = begin(link, kept)
            assertEquals(false, shows(closed))
            anew.close()
        }
    }
}
