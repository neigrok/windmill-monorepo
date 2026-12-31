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
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasNoClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.core.content.IntentCompat
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode
import works.windmill.coach.AwaitedAnswer
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachRefusal
import works.windmill.coach.CoachStands
import works.windmill.coach.FieldFake
import works.windmill.coach.FieldKey
import works.windmill.coach.KeptPicture
import works.windmill.coach.Standing
import works.windmill.coach.field.attachTakenPhotos
import works.windmill.coach.field.pictureBytes
import works.windmill.coach.question
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.Made
import works.windmill.gym.coach.answer
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.Routine
import works.windmill.pictures.Phone
import works.windmill.pictures.assertFieldInSightOverKeyboard
import works.windmill.pictures.waitFor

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
    fun `Coach says what it can do, and the ways to begin stand over the field`() = inCoach(CoachRig(emptyList(), hasTalk = false)) {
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

        type("Big goal")
        assertGone("Add screenshot", "Build my own")
    }

    @Test
    fun `Coach says who it is only while nothing was asked, which nobody knows until every conversation is here`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            assertGone("Hi, I’m Coach. I can help you with:", "Add screenshot")

            rig.talks.isWhole = false
            runBlocking { rig.talks.delete("big") }
            waitForIdle()
            assertGone("Hi, I’m Coach. I can help you with:", "Add screenshot")

            rig.talks.isWhole = true
            waitForIdle()
            assertShows("Hi, I’m Coach. I can help you with:", "Add screenshot")
        }
    }

    @Test
    fun `each conversation keeps what is typed in it`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            type("Big goal")

            openTalk()
            assertEquals("", typed())
            type("Can it be lighter?")

            tapSymbol("History")
            tapSymbol("New chat")
            assertEquals("Big goal", typed())
            assertEquals(mapOf(FieldKey() to "Big goal", FieldKey("big") to "Can it be lighter?"), rig.talks.typed.mapValues { it.value.text })
        }
    }

    @Test
    fun `a question goes once it holds something, fits and is kept`() {
        val rig = CoachRig(emptyList())
        val sent = mutableListOf<Pair<String?, String?>>()
        rig.calls = CoachCalls(
            onSend = { field, conversation ->
                sent += conversation to rig.talks.typed[field]?.text
                null
            },
        )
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

            rig.talks.typed.getValue(FieldKey("big")).writes = false
            type("Bigger goal")
            tapSymbol("Ask Coach")
            assertShows("Your draft couldn’t be saved. Try again.")
            assertEquals(1, sent.size)
        }
    }

    @Test
    fun `a question from a new chat leaves the field and opens the conversation it began, and a second tap sends nothing`() {
        val rig = CoachRig(emptyList())
        val standsIn = CompletableDeferred<String>()
        var sent = 0
        rig.calls = CoachCalls(
            onSend = { _, _ ->
                sent += 1
                // The store empties the field with the same write that sends the question.
                standsIn.await().also { rig.talks.typed.clear() }
            },
        )
        inCoach(rig) {
            type("Big goal")
            tapSymbol("Ask Coach")
            tapSymbol("Ask Coach")
            assertShows("Big goal")

            rig.talks.tell("small", question("q1", "Is a deload due?", "2030-06-15T10:00:00"))
            standsIn.complete("small")
            waitForIdle()
            assertShows("Is a deload due?")
            assertEquals("" to 1, typed() to sent)

            // The field of the next new chat is empty too.
            tapSymbol("History")
            tapSymbol("New chat")
            assertGone("Is a deload due?")
            assertEquals("", typed())
        }
    }

    @Test
    fun `a question that the service did not take comes back to its field, in the conversation that is open`() {
        val rig = CoachRig(emptyList())
        rig.calls = CoachCalls(onSend = { field, conversation -> conversation.also { rig.talks.typed.getValue(field).text = "" } })
        inCoach(rig) {
            openTalk()
            type("Big goal")
            tapSymbol("Ask Coach")
            assertEquals("", typed())

            rig.talks.typed.getValue(FieldKey("big")).text = "Big goal"
            rig.talks.tell("big", question("q2", "Is a deload due?", "2030-06-15T10:20:00"))
            waitForIdle()
            assertEquals("Big goal", typed())
        }
    }

    @Test
    fun `nothing stands over a question as it leaves a new chat, and whoever went to another conversation by then stays there`() {
        val rig = CoachRig(emptyList())
        val standsIn = CompletableDeferred<String>()
        val onSend: suspend (FieldKey, String?) -> String? = { _, _ -> standsIn.await() }
        rig.calls = CoachCalls(onSend = onSend)
        inCoach(rig) {
            type("Big goal")
            tapSymbol("Ask Coach")
            rig.talks.tell("small", question("q1", "Is a deload due?", "2030-06-15T10:00:00"))
            rig.calls = CoachCalls(awaited = AwaitedAnswer("small", isStopping = false), onSend = onSend)
            waitForIdle()
            assertGone("Answer in progress")

            openTalk()
            standsIn.complete("small")
            waitForIdle()
            assertGone("Is a deload due?")
            assertShows("This would suit you.")
        }
    }

    @Test
    fun `while another conversation is answered the next question waits, and one tap leads there`() {
        val rig = CoachRig(emptyList())
        rig.calls = CoachCalls(awaited = AwaitedAnswer("big", isStopping = false), onSend = { _, _ -> null })
        inCoach(rig) {
            type("Big goal")
            assertShows("Answer in progress")
            onNodeWithContentDescription("Ask Coach").assertIsNotEnabled()

            tap("View chat")
            assertShows("This would suit you.")
            assertGone("Answer in progress")
        }
    }

    @Test
    fun `without a connection the question stays, and Try again sends it as it stands now`() {
        val rig = CoachRig(emptyList())
        val sent = mutableListOf<String?>()
        rig.calls = CoachCalls(
            refusal = CoachRefusal(CoachRefusal.Why.Offline),
            onSend = { field, _ ->
                sent += rig.talks.typed[field]?.text
                null
            },
        )
        inCoach(rig) {
            type("Big goal")
            assertShows("No connection. Your question is kept here.")
            tap("Try again")
            assertEquals(listOf<String?>("Big goal"), sent)

            type("")
            assertGone("Try again")
        }
    }

    @Test
    fun `a phone without a network says so before anything is asked, and an answer that broke off that it is fetched again`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            openTalk()
            type("Big goal")
            rig.calls = CoachCalls(isOffline = true, onSend = { _, _ -> null })
            waitForIdle()
            assertShows("Coach needs a connection.")
            assertEquals("Big goal", typed())

            rig.calls = CoachCalls(isOffline = true, refusal = CoachRefusal(CoachRefusal.Why.Offline), onSend = { _, _ -> null })
            waitForIdle()
            assertShows("No connection. Your question is kept here.")
            assertGone("Coach needs a connection.")

            val broken = AwaitedAnswer("big", isStopping = false, isReconnecting = true)
            rig.calls = CoachCalls(awaited = broken, isOffline = true, onSend = { _, _ -> null }, onStop = {})
            waitForIdle()
            assertShows("Reconnecting…")
            assertGone("Coach needs a connection.")
        }
    }

    @Test
    fun `whatever keeps a question back says so, and offers what helps`() {
        val rig = CoachRig(emptyList(), hasTalk = false)
        val back = LocalDate.parse("2030-11-01")
        inCoach(rig) {
            val said = CoachRefusal.Why.entries.associateWith { why ->
                rig.calls = CoachCalls(refusal = CoachRefusal(why, back), onSend = { _, _ -> null }, onSignIn = {}, onUpdate = {})
                waitForIdle()

                spoken().dropWhile { it != "Build my own" }.drop(1).takeWhile { it != "Ask about your training" }.filter { it != "Add photo" }
            }

            val shared = "Coach’s shared free AI capacity is"
            val noDoor = "Signing in does not bypass this limit."
            val expected = mapOf(
                CoachRefusal.Why.AllowanceUsed to listOf("You have used all of your AI allowance. Sign in to continue.", "Sign in"),
                CoachRefusal.Why.AllowanceHeld to listOf(
                    "Your earlier AI requests hold the rest of your AI allowance until their cost is confirmed, at most 10 minutes after each began.",
                    "Sign in",
                ),
                CoachRefusal.Why.AllowanceTooSmall to listOf("This request needs more AI capacity than your remaining allowance.", "Sign in"),
                CoachRefusal.Why.AllowanceLacksRoom to listOf("Your AI allowance has no room for this request.", "Sign in"),
                CoachRefusal.Why.DayUsed to listOf("$shared unavailable for today. $noDoor It comes back on November 1."),
                CoachRefusal.Why.MonthUsed to listOf("$shared unavailable for this month. $noDoor It comes back on November 1."),
                CoachRefusal.Why.PlacesTaken to listOf(
                    "Your earlier AI requests hold every slot you have. Each frees when its cost is confirmed, at most 10 minutes after it began.",
                ),
                CoachRefusal.Why.Busy to listOf("You can ask again later."),
                CoachRefusal.Why.SignIn to listOf("Coach needs your workout log. Please sign in.", "Sign in"),
                CoachRefusal.Why.Update to listOf("This version can’t ask Coach any more. Update Windmill to continue.", "Get the update"),
                CoachRefusal.Why.Offline to listOf("No connection. Your question is kept here."),
                CoachRefusal.Why.StillArriving to listOf("Your log is still arriving on this phone. Ask again in a moment."),
                CoachRefusal.Why.AnsweringInGym to listOf("Coach is still answering in Gym. Send this once it’s done."),
                CoachRefusal.Why.AnsweringInRoadmap to listOf("Coach is still answering in Roadmap. Send this once it’s done."),
                CoachRefusal.Why.DidNotAnswer to listOf("Coach didn’t answer. Try again in a moment."),
            )
            assertEquals(expected, said)
        }
    }

    @Test
    fun `an answer of an account that is paused does not go on, and what arrived of it stays`() {
        val rig = CoachRig(emptyList())
        rig.calls = CoachCalls(isSignedIn = true, isPaused = true, onSend = { _, _ -> null }, onStop = {}, onSignIn = {})
        inCoach(rig) {
            openTalk()
            rig.talks.tell("big", answer("a1", "Half an answer", "2030-06-15T10:00:10", Standing.Working(latest = null)))
            waitForIdle()

            assertShows("Half an answer")
            assertNoButton("Stop response")
            onNodeWithContentDescription("Ask Coach").assertIsNotEnabled()
        }
    }

    @Test
    fun `while an answer is written here Stop stands where the arrow was, and the next question is typed and waits`() {
        val rig = CoachRig(emptyList())
        var stops = 0
        rig.calls = CoachCalls(onSend = { _, _ -> null }, onStop = { stops += 1 })
        inCoach(rig) {
            openTalk()
            type("Big goal")

            rig.talks.tell("big", answer("a1", "", "2030-06-15T10:00:10", Standing.Working(latest = null)))
            waitForIdle()
            assertNoButton("Ask Coach")
            tapSymbol("Stop response")
            assertEquals(1, stops)

            type("Big goal\nSmall steps")
            assertEquals("Big goal\nSmall steps", rig.talks.typed.getValue(FieldKey("big")).text)

            rig.calls = CoachCalls(awaited = AwaitedAnswer("big", isStopping = true), onSend = { _, _ -> null }, onStop = { stops += 1 })
            waitForIdle()
            onNodeWithContentDescription("Stop response").assertIsNotEnabled()

            rig.calls = CoachCalls(onSend = { _, _ -> null }, onStop = { stops += 1 })
            rig.talks.tell("big", answer("a1", "", "2030-06-15T10:00:10", Standing.WorkingElsewhere))
            waitForIdle()
            assertNoButton("Stop response")
            onNodeWithContentDescription("Ask Coach").assertIsNotEnabled()

            rig.talks.tell("big", answer("a1", "Rest a week.", "2030-06-15T10:00:10"))
            waitForIdle()
            onNodeWithContentDescription("Ask Coach").assertIsEnabled()
            assertEquals("Big goal\nSmall steps", typed())
        }
    }

    @Test
    fun `an allowance that is used says when it is back, or what gives more`() {
        val rig = CoachRig(emptyList(), hasTalk = false)
        var asked = ""
        inCoach(rig) {
            rig.calls = CoachCalls(refusal = CoachRefusal(CoachRefusal.Why.AllowanceUsed), onSignIn = { asked += "sign in " })
            waitForIdle()
            assertShows("You have used all of your AI allowance. Sign in to continue.")
            tap("Sign in")

            val november = CoachRefusal(CoachRefusal.Why.AllowanceUsed, LocalDate.parse("2030-11-01"))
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

    // In German at the largest text, on a phone of 800 dp, with a keyboard of 300.
    @Test
    fun `over the keyboard the field and its arrow stay whole, what holds a question up scrolls over them, and what was offered gives way`() {
        val monthUsed = CoachRefusal(CoachRefusal.Why.MonthUsed, LocalDate.parse("2030-07-01"))
        val rig = CoachRig(emptyList(), hasRoutines = false, hasTalk = false)
        rig.calls = CoachCalls(onSend = { _, _ -> null }, refusal = monthUsed)

        Phone(360, 800, language = "de", textScale = 2f).hold()
        inCoach(rig) {
            val title = onNode(isHeading() and hasText("Coach")).fetchSemanticsNode().boundsInRoot
            val offered = onNodeWithText("Screenshot hinzufügen").assertIsDisplayed()
            assertTrue(offered.fetchSemanticsNode().boundsInRoot.top >= title.bottom)
            val arrow = { onNodeWithContentDescription("Coach fragen").fetchSemanticsNode().boundsInRoot }
            val whole = arrow().size

            assertFieldInSightOverKeyboard(height = 300)
            offered.assertIsNotDisplayed()
            val field = onNode(hasSetTextAction()).fetchSemanticsNode().boundsInRoot
            assertEquals(whole, arrow().size)
            assertTrue(arrow().bottom <= 500)

            val told = onNodeWithText("Die gemeinsame kostenlose KI-Kapazität", substring = true)
            val shown = told.fetchSemanticsNode().boundsInRoot
            assertTrue(shown.top >= title.bottom)
            assertTrue(told.end() > field.top)

            told.performTouchInput { swipeUp() }
            waitForIdle()
            assertTrue(told.end() <= field.top)
        }
    }

    // Where the words end, seen or not.
    private fun SemanticsNodeInteraction.end(): Float {
        val node = fetchSemanticsNode()
        return node.positionInRoot.y + node.size.height
    }

    @Test
    fun `a question waits while the account changes, and a Windmill without Coach still reads what was said`() {
        val rig = CoachRig(emptyList())
        inCoach(rig) {
            type("Big goal")
            rig.calls = CoachCalls(CoachStands.AccountChanges, onSend = { _, _ -> null })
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
        rig.onKeep = { kept += 1 }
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
        val rig = CoachRig(emptyList(), hasRoutines = false, hasTalk = false)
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
            val other = CoachRig(emptyList(), hasRoutines = false, hasTalk = false)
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
            waitUntil(timeoutMillis = 10_000) { rig.talks.typed[FieldKey("big")]?.picture != null }
            assertEquals(null, rig.talks.typed[FieldKey()]?.picture)
            assertEquals(emptyList<String>(), app.cacheDir.resolve("taken-photos").list().orEmpty().toList())

            openTalk()
            tapSymbol("Remove photo")
            assertEquals(null, rig.talks.typed.getValue(FieldKey("big")).picture)
        }
    }

    @Test
    fun `a photo that is not sent yet opens large, and Back leads to what is typed beside it`() {
        val rig = CoachRig(emptyList())
        rig.talks.typed[FieldKey("big")] = FieldFake("Big goal", KeptPicture("goal", pictureBytes()))
        inCoach(rig) {
            openTalk()
            waitFor(hasContentDescription("Photo"))
            tapSymbol("Photo")
            waitFor(hasContentDescription("Photo") and hasNoClickAction())
            assertGone("This would suit you.")

            tapSymbol("Back")
            assertEquals("Big goal", typed())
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
