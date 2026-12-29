package works.windmill.gym.coach.field

import android.app.Activity
import android.content.ComponentName
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.core.content.IntentCompat
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode
import works.windmill.gym.coach.CoachCalls
import works.windmill.gym.coach.CoachRefusal
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.CoachStands
import works.windmill.gym.coach.Made
import works.windmill.gym.coach.Standing
import works.windmill.gym.coach.answer
import works.windmill.gym.coach.pictureBytes
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.Routine

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@OptIn(ExperimentalTestApi::class)
class CoachFieldTest {
    private val app = RuntimeEnvironment.getApplication()

    @Before
    fun `the empty activity is known`() {
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true)
        RuntimeEnvironment.setQualifiers("en-w412dp-h915dp-mdpi")
        attachTakenPhotos(app)
    }

    private fun inCoach(rig: CoachRig, steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            setContent { rig.Room() }
            waitForIdle()
            tap("Coach")
            steps()
        }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
        onAllNodesWithContentDescription(says).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.openTalk() {
        tapSymbol("History")
        tap("Big talk")
    }

    private fun AndroidComposeUiTest<ComponentActivity>.type(words: String) {
        onAllNodes(hasSetTextAction()).onLast().performTextReplacement(words)
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.typed(): String =
        onAllNodes(hasSetTextAction()).onLast().fetchSemanticsNode().config[SemanticsProperties.EditableText].text

    private fun AndroidComposeUiTest<ComponentActivity>.assertShows(vararg words: String) =
        words.forEach { onAllNodesWithText(it).onFirst().assertIsDisplayed() }

    private fun AndroidComposeUiTest<ComponentActivity>.assertGone(vararg words: String) =
        words.forEach { onAllNodesWithText(it).assertCountEquals(0) }

    private fun AndroidComposeUiTest<ComponentActivity>.assertNoButton(vararg says: String) =
        says.forEach { onAllNodesWithContentDescription(it).assertCountEquals(0) }

    // What TalkBack says of the page, in the order it stands there.
    private fun AndroidComposeUiTest<ComponentActivity>.spoken(): List<String> {
        val root = onAllNodes(isRoot()).onFirst().fetchSemanticsNode()
        fun under(node: SemanticsNode): List<SemanticsNode> =
            listOf(node) + node.children.flatMap(::under)

        return under(root).filterNot { it.boundsInRoot.isEmpty }.sortedBy { it.boundsInRoot.top }.mapNotNull { node ->
            val says = node.config.getOrNull(SemanticsProperties.ContentDescription)
            (says ?: node.config.getOrNull(SemanticsProperties.Text)?.map { it.text })?.joinToString(" ")
        }
    }

    @Test
    fun `Coach says what it can do, and the ways to begin stand over the field`() = inCoach(CoachRig(emptyList())) {
        val greeting = listOf(
            "Hi, I’m Coach. I can help you with:",
            "Build — a program from a screenshot or your own words.",
            "Goals — tell me your goals, and I will plan for them.",
            "Notes — I save important facts, like an old injury.",
            "Changes — ask me, and I suggest changes to your routines.",
            "Add screenshot",
            "Build my own",
        )
        val spoken = spoken()
        assertEquals(greeting, spoken.filter { it in greeting })
        assertEquals(true, spoken.indexOf("Build my own") < spoken.indexOf("Ask about your training"))

        // Nothing takes a question yet, so nothing offers to.
        assertNoButton("Ask Coach", "Stop response")
    }

    @Test
    fun `each conversation keeps what is typed in it`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            type("Big goal")
            assertGone("Add screenshot", "Build my own")

            openTalk()
            assertEquals("", typed())
            type("Can it be lighter?")

            tapSymbol("History")
            tapSymbol("New chat")
            assertEquals("Big goal", typed())
            assertEquals(mapOf(null to "Big goal", "big" to "Can it be lighter?"), rig.talks.typed.mapValues { it.value.text })
        }
    }

    @Test
    fun `a question goes once it holds something, fits and is kept`() {
        val rig = CoachRig(emptyList())
        val sent = mutableListOf<Pair<String?, String?>>()
        rig.calls = CoachCalls(onSend = { sent += it to rig.talks.typed[it]?.text })
        inCoach(rig) {
            openTalk()
            val send = onNodeWithContentDescription("Ask Coach")
            send.assertIsNotEnabled()

            type("Big goal ".repeat(5))
            assertShows("Too long by 5 characters. The limit is 40.")
            send.assertIsNotEnabled()

            type("Big goal")
            assertGone("Too long by 5 characters. The limit is 40.")
            send.assertIsEnabled()
            tapSymbol("Ask Coach")
            assertEquals(listOf("big" to "Big goal"), sent)

            rig.talks.typed.getValue("big").writes = false
            type("Bigger goal")
            tapSymbol("Ask Coach")
            assertShows("Your draft couldn’t be saved. Try again.")
            assertEquals(1, sent.size)
        }
    }

    @Test
    fun `while an answer is written here Stop stands where the arrow was, and elsewhere the next question waits`() {
        val rig = CoachRig(emptyList())
        var stops = 0
        rig.calls = CoachCalls(onSend = {}, onStop = { stops += 1 })
        inCoach(rig) {
            openTalk()
            type("Big goal")

            rig.talks.tell("big", answer("a1", "", "2030-06-15T10:00:10", Standing.Working(latest = null)))
            waitForIdle()
            assertNoButton("Ask Coach")
            tapSymbol("Stop response")
            assertEquals(1, stops)

            rig.talks.tell("big", answer("a1", "", "2030-06-15T10:00:10", Standing.WorkingElsewhere))
            waitForIdle()
            assertNoButton("Stop response")
            onNodeWithContentDescription("Ask Coach").assertIsNotEnabled()
        }
    }

    @Test
    fun `an allowance that is used says when it is back, or what gives more`() {
        val rig = CoachRig(emptyList())
        var asked = ""
        inCoach(rig) {
            rig.calls = CoachCalls(refusal = CoachRefusal.AllowanceUsed(until = null), onSignIn = { asked += "sign in " })
            waitForIdle()
            assertShows("You have used all of your AI allowance. Sign in to continue.")
            tap("Sign in")

            val november = CoachRefusal.AllowanceUsed(LocalDate.parse("2030-11-01"))
            rig.calls = CoachCalls(isSignedIn = true, refusal = november, onWindmillOne = { asked += "windmill one" })
            waitForIdle()
            assertShows("You have used all of your AI allowance. It renews on November 1.")
            tap("Get Windmill One")
            assertEquals("sign in windmill one", asked)

            rig.calls = CoachCalls(isSignedIn = true, refusal = november)
            waitForIdle()
            assertGone("Get Windmill One", "Sign in", "Add screenshot")
        }
    }

    @Test
    fun `a question waits while the account changes, and a Windmill without Coach still reads what was said`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            type("Big goal")
            rig.calls = CoachCalls(CoachStands.AccountChanges, onSend = {})
            waitForIdle()
            assertShows("Your account is changing", "Your question is kept here.")
            assertEquals("Big goal", typed())
            onNodeWithContentDescription("Ask Coach").assertIsNotEnabled()

            rig.calls = CoachCalls(CoachStands.Absent)
            waitForIdle()
            assertShows("This Windmill does not have Coach", "You can still read your log.")
            onAllNodes(hasSetTextAction()).assertCountEquals(0)

            openTalk()
            assertShows("This would suit you.")
            onAllNodes(hasSetTextAction()).assertCountEquals(0)
        }
    }

    @Test
    fun `routines that were made signed out lie on this phone alone, and one tap keeps them`() {
        val rig = CoachRig(emptyList())
        var kept = 0
        val made = Made.OfRoutine(Routine("legs", "Legs", listOf(PlanLine("leg-curl"))))
        rig.calls = CoachCalls(onKeepRoutines = { kept += 1 })
        inCoach(rig) {
            openTalk()
            assertGone("Only on this phone · Keep\u00A0it")

            rig.talks.tell("big", answer("a1", "Your routine is ready.", "2030-06-15T10:00:10", made = listOf(made)))
            waitForIdle()
            tap("Only on this phone · Keep\u00A0it")
            assertEquals(1, kept)
        }
    }

    @Test
    fun `an empty gym opens on Coach, until the person begins without it`() {
        val rig = CoachRig(emptyList(), hasRoutines = false)
        rig.talks.offersSetup = true
        runAndroidComposeUiTest<ComponentActivity> {
            setContent { rig.Room() }
            waitForIdle()
            assertShows("Hi, I’m Coach. I can help you with:")

            tap("Build my own")
            assertEquals(false, rig.talks.offersSetup)
            assertShows("New routine")
        }

        runAndroidComposeUiTest<ComponentActivity> {
            val other = CoachRig(emptyList(), hasRoutines = false)
            setContent { other.Room() }
            waitForIdle()
            assertGone("Hi, I’m Coach. I can help you with:")
        }
    }

    // One may go on to another conversation while the camera is open over the app.
    @Test
    fun `a taken photo comes to the conversation it was taken for, and its file goes`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            openTalk()
            tapSymbol("Add photo")
            assertShows("Photo library", "Take photo", "Choose file")
            tap("Take photo")

            val asked = shadowOf(activity!!).nextStartedActivityForResult.intent
            val address = checkNotNull(IntentCompat.getParcelableExtra(asked, MediaStore.EXTRA_OUTPUT, Uri::class.java))
            checkNotNull(app.contentResolver.openOutputStream(address)).use { it.write(pictureBytes()) }

            tapSymbol("History")
            tapSymbol("New chat")
            runOnUiThread { shadowOf(activity!!).receiveResult(asked, Activity.RESULT_OK, null) }
            waitUntil(timeoutMillis = 10_000) { rig.talks.typed["big"]?.picture != null }
            assertEquals(null, rig.talks.typed[null]?.picture)
            assertEquals(emptyList<String>(), app.cacheDir.resolve("taken-photos").list().orEmpty().toList())

            openTalk()
            tapSymbol("Remove photo")
            assertEquals(null, rig.talks.typed.getValue("big").picture)
        }
    }

    @Test
    fun `a phone without a camera does not offer it, and one without files says so`() {
        shadowOf(app.packageManager).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, false)
        shadowOf(app).checkActivities(true)
        inCoach(CoachRig(emptyList())) {
            tapSymbol("Add photo")
            assertGone("Take photo")

            tap("Choose file")
            assertShows("There is no app for that here.")
        }
    }
}
