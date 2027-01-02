package works.windmill.gym.coach.proposal

import android.content.ComponentName
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.assertAll
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.isNotEnabled
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.coach.moment
import works.windmill.gym.RefusedChange
import works.windmill.gym.RefusedSet
import works.windmill.gym.WhyRefused
import works.windmill.gym.coach.Author
import works.windmill.gym.coach.Change
import works.windmill.gym.coach.ChangeKind
import works.windmill.gym.coach.ChangedValue
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.DecisionRefusal
import works.windmill.gym.coach.Made
import works.windmill.gym.coach.NotApplied
import works.windmill.gym.coach.Note
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.OutdatedBy
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.Sides
import works.windmill.gym.coach.Verdict
import works.windmill.gym.coach.answer
import works.windmill.gym.coach.heavier
import works.windmill.gym.coach.proposal
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Lift

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ProposalTest {
    private val heavy = proposal("heavy", changes = listOf("back-squat", "leg-curl", "chin-up").map(::heavier), unchanged = 1)
    private val heavyId = ProposalId.OfRoutine("heavy")

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h915dp-mdpi")
    }

    private fun inRoom(rig: CoachRig, steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            val restoration = StateRestorationTester(this)
            restoration.setContent { rig.Room() }
            waitForIdle()
            steps(restoration)
        }

    private fun inTalk(rig: CoachRig, steps: AndroidComposeUiTest<ComponentActivity>.(StateRestorationTester) -> Unit) =
        inRoom(rig) { restoration ->
            tap("Coach")
            onAllNodesWithContentDescription("History").onLast().performClick()
            waitForIdle()
            tap("Big talk")
            steps(restoration)
        }

    private fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
        onAllNodesWithText(words).onLast().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.tapFirst(words: String) {
        onAllNodesWithText(words).onFirst().performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.assertShows(words: String) =
        onAllNodesWithText(words).onFirst().assertIsDisplayed()

    private fun AndroidComposeUiTest<ComponentActivity>.assertGone(vararg words: String) =
        words.forEach { onAllNodesWithText(it).assertCountEquals(0) }

    private fun AndroidComposeUiTest<ComponentActivity>.goBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    // What TalkBack says of the last part of the conversation.
    private fun AndroidComposeUiTest<ComponentActivity>.spokenCard(): List<String> {
        val card = onAllNodes(hasScrollToIndexAction()).onLast().fetchSemanticsNode().children.last()
        val nodes = generateSequence(listOf(card)) { level -> level.flatMap { it.children }.ifEmpty { null } }.flatten().toList()

        return nodes.sortedBy { it.boundsInRoot.top }.mapNotNull { node ->
            val says = node.config.getOrNull(SemanticsProperties.ContentDescription)
            (says ?: node.config.getOrNull(SemanticsProperties.Text)?.map { it.text })?.joinToString(" ")
        }
    }

    @Test
    fun `a card tells the first changes, each in one breath, and the rest when it is asked`() = inTalk(CoachRig(listOf(heavy))) {
        val expected = listOf(
            "Legs 3 suggested changes",
            "Changed, Back Squat Sets, 3 to 4 Reps, 5 Load, 100\u00A0kg to 102.5\u00A0kg",
            "Changed, Leg Curl Sets, 3 to 4 Reps, 5 Load, 100\u00A0kg to 102.5\u00A0kg",
            "1 more change", "Reject", "Apply",
        )
        assertEquals(expected, spokenCard())

        tap("1 more change")
        assertShows("No change: 1 movement")
        assertGone("From Coach")
    }

    @Test
    fun `a card tells a rest in its shorter words and sets that differ one by one, and during a workout that it is for the next`() {
        val even = List(2) { SetTarget(5, 100.0) }
        val uneven = listOf(SetTarget(5, 100.0), SetTarget(5, 110.0))
        val values = listOf(ChangedValue.Target(Sides.Changed(even, uneven)), ChangedValue.Rest(Sides.Changed(120, 150)))
        val changed = proposal("changed", changes = listOf(Change(ChangeKind.Retargeted, "back-squat", values)))
        val rig = CoachRig(listOf(changed), isTraining = true)

        inRoom(rig) {
            onAllNodesWithContentDescription("Coach").onLast().performClick()
            waitForIdle()
            onAllNodesWithContentDescription("History").onLast().performClick()
            waitForIdle()
            tap("Big talk")

            val expected = listOf(
                "Legs 1 suggested change · next time",
                "Changed, Back Squat Target, 2 × 5 at 100\u00A0kg to 5 × 100\u00A0kg, 5 × 110\u00A0kg Rest, 2 min to 150 s",
                "Reject", "Apply",
            )
            assertEquals(expected, spokenCard())

            tap("Back Squat")
            assertShows("1 change · next time")
        }
    }

    @Test
    fun `a person applies a proposal from its card, and the other one still waits`() {
        val rig = CoachRig(listOf(proposal("first"), proposal("second", "Arms")))
        inTalk(rig) {
            tap("Apply")
            assertEquals(listOf(ProposalId.OfRoutine("second") to Verdict.Apply), rig.talks.decisions)
            assertShows("Applied · Arms")
            assertShows("1 suggested change")
            onNodeWithText("Apply").assertIsEnabled()
        }
    }

    @Test
    fun `a card's changes open its review, which applies it as well`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            tap("Back Squat")
            assertShows("From Coach")
            assertShows("3 changes")
            assertEquals(emptyList<Any>(), rig.talks.decisions)

            tap("Apply")
            assertEquals(listOf(heavyId to Verdict.Apply), rig.talks.decisions)
            assertGone("From Coach", "Reject", "Apply")
            assertShows("Applied · Legs")
        }
    }

    @Test
    fun `while an Apply is under way its card and its review say so, and no proposal takes another answer`() {
        val rig = CoachRig(listOf(proposal("first"), proposal("second", "Arms")))
        inTalk(rig) {
            runBlocking { rig.talks.slowly.lock() }
            tap("Apply")
            onNodeWithText("Applying…").assertIsNotEnabled()
            onNodeWithText("Apply").assertIsNotEnabled()
            onAllNodesWithText("Reject").assertAll(isNotEnabled())

            tap("Applying…")
            tap("Apply")
            tap("Reject")
            tap("Back Squat")
            assertShows("From Coach")
            onAllNodesWithText("Applying…").onLast().assertIsNotEnabled()
            onAllNodesWithText("Reject").assertAll(isNotEnabled())

            tap("Applying…")
            rig.talks.slowly.unlock()
            waitForIdle()
            assertEquals(listOf(ProposalId.OfRoutine("second") to Verdict.Apply), rig.talks.decisions)
        }
    }

    @Test
    fun `what a decision came to is said at the foot only where its card is out of sight, and else to TalkBack alone`() {
        val manager = shadowOf(RuntimeEnvironment.getApplication().getSystemService(AccessibilityManager::class.java))
        manager.setEnabled(true)
        fun announced() = manager.sentAccessibilityEvents
            .filter { @Suppress("DEPRECATION") (it.eventType == AccessibilityEvent.TYPE_ANNOUNCEMENT) }
            .map { it.text.joinToString("") }

        val seen = CoachRig(listOf(heavy))
        inTalk(seen) {
            tap("Apply")
            onAllNodesWithText("Applied · Legs").assertCountEquals(1)
            assertEquals(listOf("Applied · Legs"), announced())
        }

        val scrolledAway = CoachRig(listOf(heavy))
        inTalk(scrolledAway) {
            scrolledAway.talks.tell("big", answer("a2", (1..40).joinToString("\n\n") { "Part $it" }, "2030-06-15T10:20:10"))
            waitForIdle()
            assertShows("Part 40")

            scrolledAway.asks.decide(heavy, Verdict.Apply)
            mainClock.advanceTimeBy(500)
            assertShows("Applied · Legs")
            assertEquals(listOf("Applied · Legs"), announced())
        }

        val halfAway = CoachRig(listOf(heavy))
        inTalk(halfAway) {
            halfAway.talks.tell("big", answer("a2", (1..14).joinToString("\n\n") { "Part $it" }, "2030-06-15T10:20:10"))
            waitForIdle()
            onNodeWithText("Apply").assertIsDisplayed()
            onNodeWithText("3 suggested changes").assertIsNotDisplayed()

            halfAway.asks.decide(heavy, Verdict.Apply)
            mainClock.advanceTimeBy(500)
            onAllNodesWithText("Applied · Legs").assertCountEquals(2)
            assertEquals(listOf("Applied · Legs"), announced())
        }
    }

    @Test
    fun `a decision is said at the foot where its card only begins to show, or its conversation has been left`() {
        val begins = CoachRig(listOf(heavy))
        inTalk(begins) {
            val long = (1..40).joinToString("\n\n") { "Part $it" }
            begins.talks.tell("big", answer("a1", long, "2030-06-15T10:00:10", made = listOf(Made.OfProposal(heavy))))
            waitForIdle()
            val talk = onAllNodes(hasScrollToIndexAction()).onLast()
            val shown = talk.fetchSemanticsNode()
            val above = shown.children.last().boundsInRoot.top - (shown.boundsInRoot.bottom - 32)
            talk.performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, above) }
            waitForIdle()

            begins.asks.decide(heavy, Verdict.Apply)
            mainClock.advanceTimeBy(500)
            onAllNodesWithText("Applied · Legs").assertCountEquals(2)
        }

        val left = CoachRig(listOf(heavy))
        inTalk(left) {
            runBlocking { left.talks.slowly.lock() }
            tap("Reject")
            onAllNodesWithContentDescription("History").onLast().performClick()
            waitForIdle()
            onAllNodesWithContentDescription("New chat").onLast().performClick()
            waitForIdle()

            left.talks.slowly.unlock()
            mainClock.advanceTimeBy(500)
            assertShows("Rejected · Legs")
        }
    }

    @Test
    fun `an Apply that the account did not follow is told on the card and over the review, and can be made again`() {
        val rig = CoachRig(listOf(heavy.copy(notApplied = NotApplied.Settled)))
        inTalk(rig) {
            assertShows("This suggestion was already answered. Not applied.")
            onNodeWithText("Try again").assertIsEnabled()

            tap("Back Squat")
            assertShows("This suggestion was already answered. Not applied.")
            tap("Try again")
            assertEquals(listOf(heavyId to Verdict.Apply), rig.talks.decisions)
        }

        val gone = heavy.copy(standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged), notApplied = NotApplied.RoutineGone)
        inTalk(CoachRig(listOf(gone))) { assertShows("Legs is no longer in your program. Not applied.") }
    }

    @Test
    fun `what was applied without a connection says that the account does not have it yet`() {
        val applied = heavy.copy(standing = ProposalStanding.Decided(Verdict.Apply))

        inTalk(CoachRig(listOf(applied.copy(isUnanswered = true)))) {
            assertShows("3 changes\nOn this phone, not yet on your account.")
        }
        inTalk(CoachRig(listOf(applied))) { assertShows("3 changes") }
    }

    @Test
    fun `a set that the account did not take is named over a proposal's review, and still once it is decided`() {
        val lost = RefusedChange("1", WhyRefused.WorkoutFinished, RefusedSet("Back Squat", Lift(102.5, 5)))
        val rig = CoachRig(listOf(heavy), refused = lost)
        inTalk(rig) {
            tap("Back Squat")
            onNodeWithText("Back Squat 102.5 × 5 not sent. This workout has already finished.").assertIsDisplayed()

            tap("Apply")
            assertEquals(listOf(heavyId to Verdict.Apply), rig.talks.decisions)

            // What the decision says passes first.
            mainClock.advanceTimeBy(11_000)
            onNodeWithText("Back Squat 102.5 × 5 not sent. This workout has already finished.").assertIsDisplayed()
        }
    }

    @Test
    fun `a rejected proposal folds to one line`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            tap("Reject")
            assertEquals(listOf(heavyId to Verdict.Dismiss), rig.talks.decisions)
            assertEquals(listOf("Rejected · Legs"), spokenCard())
        }
    }

    @Test
    fun `a decision under way is not taken twice, nor against itself`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            runBlocking { rig.talks.slowly.lock() }
            tap("Reject")
            onNodeWithText("Reject").assertIsNotEnabled()
            onNodeWithText("Apply").assertIsNotEnabled()

            rig.asks.decide(heavy, Verdict.Dismiss)
            rig.asks.keep(NoteDraft.new("big", hint = null).copy(text = "Big goal"))
            waitForIdle()
            assertEquals(emptyList<Note>(), rig.talks.notes)

            rig.talks.slowly.unlock()
            waitForIdle()
            assertEquals(listOf(heavyId to Verdict.Dismiss), rig.talks.decisions)
            assertEquals(listOf("Big goal"), rig.talks.notes.map { it.text })
        }
    }

    @Test
    fun `a routine goes only after a question, which one can say no to`() {
        val tool = Author.Agent("Claude")
        val rig = CoachRig(
            emptyList(),
            tools = listOf(proposal("gone", "Arms", isRemoval = true, author = tool), proposal("other", isRemoval = true, author = tool)),
        )
        inRoom(rig) {
            tap("Arms · a removal")
            tap("Remove")
            assertShows("Remove Arms?")
            assertShows("Claude suggested this. Your past Arms workouts stay in the log.")
            tap("Cancel")
            assertEquals(emptyList<Any>(), rig.talks.decisions)

            tap("Remove")
            tap("Remove routine")
            assertEquals(listOf(ProposalId.OfRoutine("gone") to Verdict.Apply), rig.talks.decisions)
            mainClock.advanceTimeBy(500)
            assertShows("Applied · Arms · routine removed")
        }
    }

    @Test
    fun `a removal asks from its card as well, about its own routine, and still once Android has ended the app`() {
        val rig = CoachRig(listOf(proposal("legs", isRemoval = true), proposal("arms", "Arms", isRemoval = true)))
        inTalk(rig) { restoration ->
            tapFirst("Remove routine")
            assertShows("Remove Legs?")
            assertShows("Coach suggested this. Your past Legs workouts stay in the log.")
            tap("Cancel")
            assertGone("Remove Legs?")
            assertEquals(emptyList<Any>(), rig.talks.decisions)

            tap("Remove routine")
            restoration.emulateSaveAndRestore()
            waitForIdle()
            assertShows("Remove Arms?")
            tap("Remove routine")
            assertEquals(listOf(ProposalId.OfRoutine("arms") to Verdict.Apply), rig.talks.decisions)
            assertShows("Applied · Arms · routine removed")
            onAllNodesWithText("Remove routine").assertCountEquals(1)
        }
    }

    @Test
    fun `a removal says when its routine was last done, where that is known`() {
        val removal = proposal("gone", "Arms", isRemoval = true, author = Author.Agent("Claude\n Code"))
        val rig = CoachRig(emptyList(), tools = listOf(removal.copy(lastDoneAt = moment("2030-06-03T18:00:00"))))
        inRoom(rig) {
            tap("Arms · a removal")
            assertShows("From Claude Code")
            onNodeWithContentDescription("Last done, Jun 3").assertIsDisplayed()

            rig.talks.change(removal)
            waitForIdle()
            onNodeWithContentDescription("Movements, 2").assertIsDisplayed()
            onNodeWithContentDescription("Last done", substring = true).assertDoesNotExist()
        }
    }

    @Test
    fun `what is not applied stays in review, with why`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            tap("Back Squat")
            rig.talks.writes = false
            tap("Apply")
            assertShows("Gym could not save this change. Try again.")
            assertShows("From Coach")
        }

        val late = CoachRig(listOf(heavy))
        inTalk(late) {
            tap("Back Squat")
            late.talks.refuses = DecisionRefusal.Outdated(OutdatedBy.RoutineChanged)
            tap("Apply")
            assertShows("Legs changed after this suggestion. Not applied.")

            late.talks.refuses = DecisionRefusal.Outdated(OutdatedBy.Replaced)
            tap("Apply")
            assertShows("A newer suggestion replaced this one. Not applied.")
        }
    }

    @Test
    fun `what goes out of date while it is reviewed can no longer be decided`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            tap("Back Squat")
            rig.talks.change(heavy.copy(standing = ProposalStanding.Outdated(OutdatedBy.Replaced)))
            waitForIdle()
            assertShows("Out of date")
            assertShows("A newer suggestion replaced this one. Nothing was applied.")
            assertGone("Apply", "Reject")

            goBack()
            assertShows("Legs · Out of date")
            assertGone("Apply", "Reject")
        }
    }

    @Test
    fun `a proposal that is gone is said to be only where all of them are here`() {
        val rig = CoachRig(listOf(heavy))
        inTalk(rig) {
            tap("Back Squat")
            rig.talks.isWhole = false
            rig.talks.propose(emptyList())
            waitForIdle()
            assertShows("Your full training history needs a connection to finish syncing.")
            assertGone("That proposal is gone")

            rig.talks.isWhole = true
            waitForIdle()
            assertShows("That proposal is gone")
        }
    }

    @Test
    fun `over the routines stands what waits, and of the rest only a tool's newest that is out of date`() {
        val outdated = ProposalStanding.Outdated(OutdatedBy.RoutineChanged)
        val tool = Author.Agent("Claude")
        val rig = CoachRig(
            emptyList(),
            tools = listOf(
                proposal("waits", author = tool, madeAt = moment("2030-06-15T18:42:00")),
                proposal("nameless", author = Author.Agent(" \n"), madeAt = moment("2030-06-12T18:42:00")),
                proposal("older", author = tool, standing = outdated),
                proposal("applied", standing = ProposalStanding.Decided(Verdict.Apply)),
                proposal("late", "Arms", author = tool, standing = outdated),
                proposal("elsewhere", "Back", author = tool, standing = outdated),
            ),
        )
        inRoom(rig) {
            val list = onAllNodes(hasScrollToIndexAction()).onLast().fetchSemanticsNode().children
            val rows = list.mapNotNull { row ->
                val nodes = generateSequence(listOf(row)) { level -> level.flatMap { it.children }.ifEmpty { null } }.flatten()
                nodes.firstNotNullOfOrNull { node -> node.config.getOrNull(SemanticsProperties.Text)?.joinToString(" ") { it.text } }
            }

            assertEquals(
                listOf(
                    "Legs · 1 change From Claude · 6:42 PM",
                    "Legs · 1 change From a connected tool · Jun 12",
                    "Arms · 1 change Out of date",
                    "Legs 2 movements",
                    "Arms 2 movements",
                ),
                rows,
            )
        }
    }

    @Test
    fun `one out of date of Coach's has its card and no row`() {
        val late: Proposal = proposal("late", standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged))
        inRoom(CoachRig(listOf(late))) { assertGone("Legs · 1 change") }
    }
}
