package works.windmill.app

import android.content.ComponentName
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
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
import works.windmill.app.account.Whose
import works.windmill.app.outside.Way
import works.windmill.core.AccountProgress
import works.windmill.core.LeaveAnswer
import works.windmill.gym.GymWay
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.shell.Room

@RunWith(RobolectricTestRunner::class)
@Config(application = PlayedApplication::class)
@OptIn(ExperimentalTestApi::class)
class RoomsAsLeftTest {
    private val app = RuntimeEnvironment.getApplication() as PlayedApplication

    private fun inApp(steps: ComposeUiTest.(ActivityController<MainActivity>) -> Unit) = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitUntilSo { app.remembered.firstPage != null }
        steps(phone)
        phone.close()
    }

    private fun ComposeUiTest.done(act: suspend () -> Unit) {
        val job = app.scope.launch { act() }
        waitUntilSo { job.isCompleted }
        waitForIdle()
    }

    private var roadmap = ""

    // Its steps are Step 1, Step 2 and so on, each after the first one.
    private fun ComposeUiTest.makeRoadmap(steps: Int) = done {
        app.roadmap.look()
        while (app.roadmap.roadmap == null) delay(10)
        roadmap = checkNotNull(app.roadmap.newRoadmapId())
        val lines = (1..steps).joinToString("\n") { "- Step $it" }
        val plan = checkNotNull(app.roadmap.readPlan("# Big plan\n\n$lines", into = null))
        app.roadmap.create(NewRoadmap(roadmap, "Big plan", plan))
    }

    private fun ComposeUiTest.writeTonight(phone: ActivityController<MainActivity>) {
        phone.newIntent(Way.WriteTonight.intent(app))
        waitUntilSo { phone.get().pageField() != null }
        waitForIdle()
        if (shows("Turn on echoes?")) tap("Leave off")
    }

    // A Gym without a routine leads to Coach by itself, once it is read.
    private fun ComposeUiTest.openRoutines() {
        tap("Gym")
        waitUntilSo { shows("Ask about your training") }
        tap("Routines")
    }

    private fun ComposeUiTest.writeRoutine(words: String) {
        openRoutines()
        tap("New routine")
        type(words)
    }

    private fun ComposeUiTest.typed(): String? =
        onAllNodes(hasSetTextAction()).fetchSemanticsNodes().singleOrNull()?.config?.get(SemanticsProperties.EditableText)?.text

    private val logSet = hasContentDescription("Log set", substring = true) and hasClickAction()

    // Goes from the journal into the room, and stops the clock at the first frame that shows the page it was left on.
    private fun ComposeUiTest.firstLook(room: String, title: String) {
        tap("Journal")
        mainClock.autoAdvance = false
        onNode(hasText(room) and hasClickAction()).performClick()
        repeat(30) { if (!shows(title)) mainClock.advanceTimeByFrame() }
    }

    // The steps in sight, each with its distance from the page's title.
    private fun ComposeUiTest.steps(): Map<String, Float> {
        val title = onNode(hasText("Locked")).fetchSemanticsNode().boundsInRoot.top
        val steps = onAllNodes(hasText("Step ", substring = true)).fetchSemanticsNodes()

        return steps.associate { it.config[SemanticsProperties.Text].first().text to it.boundsInRoot.top - title }
    }

    @Test
    fun `a room is at the first look as it was left, to the row and the letter`() = inApp { phone ->
        makeRoadmap(steps = 80)
        tap("Skip")
        tap("Roadmap")
        waitUntilSo { shows("Big plan") }
        onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Show all"))
        tap("Show all")
        onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Step 60"))
        waitForIdle()
        val left = steps()
        assertEquals(true, "Step 60" in left)

        writeTonight(phone)
        firstLook("Roadmap", title = "Locked")
        assertEquals(left, steps())
    }

    @Test
    fun `words that are half typed stand in their field at the first look`() = inApp { phone ->
        tap("Skip")
        writeRoutine("Big day")

        writeTonight(phone)
        firstLook("Gym", title = "New routine")
        assertEquals("Big day", typed())
    }

    @Test
    fun `a workout that Done has opened in the log is there at the first look`() = inApp { phone ->
        tap("Skip")
        writeRoutine("Big day")
        tap("Add movement")
        tap("Back Squat")
        tap("Add")
        tap("Save")

        tap("Start")
        waitUntilSo { onAllNodes(logSet).fetchSemanticsNodes().isNotEmpty() }
        onNode(logSet).performClick()
        tap("Finish")
        tap("Done")
        waitUntilSo { shows("Big day") && shows("Back Squat") }

        writeTonight(phone)
        firstLook("Gym", title = "Big day")
        assertEquals(true, shows("Back Squat"))
    }

    @Test
    fun `a step that was deleted while a person was elsewhere has no page any more`() = inApp { phone ->
        makeRoadmap(steps = 3)
        tap("Skip")
        tap("Roadmap")
        tap("Step 2")
        waitUntilSo { shows("New subtask") }

        writeTonight(phone)
        done {
            val opened = (checkNotNull(app.roadmap.roadmap).roadmaps.open(roadmap) as Opening.Read).roadmap
            val step = opened.names().getValue("Step 2")
            app.roadmap.delete((app.roadmap.deletionOfStep(roadmap, step) as Ended.Made).value)
        }
        tap("Journal")
        tap("Roadmap")
        waitUntilSo { shows("Step 1") && shows("Step 3") }
        assertEquals(false, shows("Step 2"))
    }

    @Test
    fun `whoever comes next finds nothing of the one who left, nor in a room that was not in sight since`() = inApp { phone ->
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
        tap("Skip")
        tap("Gym")
        tap("Keep working on this phone")
        tap("New routine")
        type("Big day")
        writeTonight(phone)

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        if (!leaving.isCompleted) app.account.answer(LeaveAnswer.KEEP)
        waitUntilSo { leaving.isCompleted && shows("Where to start?") }

        openRoutines()
        assertEquals(null, typed())
    }

    @Test
    fun `both rooms stand as they were left once Android has ended the app`() = inApp { phone ->
        makeRoadmap(steps = 3)
        tap("Skip")
        writeRoutine("Big day")
        writeTonight(phone)
        tap("Journal")
        tap("Roadmap")
        tap("New step")
        onNode(hasSetTextAction() and hasContentDescription("Name this step")).performTextReplacement("Big task")
        waitForIdle()

        val kept = Bundle()
        phone.pause().stop().saveInstanceState(kept).destroy()
        val again = Robolectric.buildActivity(MainActivity::class.java, Intent(Intent.ACTION_MAIN)).setup(kept)
        waitUntilSo { shows("Big task") }

        writeTonight(again)
        tap("Journal")
        tap("Gym")
        waitUntilSo { typed() == "Big day" }
        again.close()
    }

    @Test
    fun `whoever is led away and back again before the page has changed is where they were`() = inApp { phone ->
        tap("Skip")
        writeRoutine("Big day")

        mainClock.autoAdvance = false
        phone.newIntent(Way.WriteTonight.intent(app))
        repeat(3) { mainClock.advanceTimeByFrame() }
        phone.newIntent(Way.InGym(GymWay.Routines).intent(app))
        repeat(3) { mainClock.advanceTimeByFrame() }
        mainClock.autoAdvance = true
        waitUntilSo { typed() == "Big day" }
    }

    @Test
    fun `a room that is forgotten while it is in front begins anew once it is entered again`() {
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))

        runComposeUiTest {
            var room by mutableStateOf(Room.Gym)
            var begun = 0
            lateinit var rooms: RoomsAsLeft
            setContent {
                rooms = rememberRoomsAsLeft()
                rooms.Standing(room) {
                    val read = retain { ++begun }
                    val typed = rememberSaveable { "word $begun" }
                    Text("$room $read $typed")
                }
            }
            val seen = mutableListOf(says())

            room = Room.Roadmap
            seen += says()
            room = Room.Gym
            seen += says()

            rooms.forget()
            room = Room.Roadmap
            seen += says()
            room = Room.Gym
            seen += says()
            assertEquals(listOf("Gym 1 word 1", "Roadmap 2 word 2", "Gym 1 word 1", "Roadmap 3 word 3", "Gym 4 word 4"), seen)
        }
    }

    private fun ComposeUiTest.says(): String {
        waitForIdle()
        return onNode(hasText("word", substring = true)).fetchSemanticsNode().config[SemanticsProperties.Text].single().text
    }

    @Test
    fun `more words than Android takes from an app stay while it turns, and never end it`() = inApp { phone ->
        val words = "word ".repeat(40_000)
        tap("Skip")
        writeRoutine("Big day")
        tap("Add movement")
        type(words)

        phone.recreate()
        waitUntilSo { typed() == words }

        val kept = Bundle()
        phone.pause().stop().saveInstanceState(kept).destroy()
        assertEquals(true, kept.isEmpty)

        val again = Robolectric.buildActivity(MainActivity::class.java, Intent(Intent.ACTION_MAIN)).setup(kept)
        openRoutines()
        assertEquals(null, typed())
        again.close()
    }
}
