package works.windmill.gym.coach

import android.content.pm.PackageManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasNoClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import java.time.Instant
import java.time.LocalDate
import kotlinx.coroutines.runBlocking
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.coach.proposal.ProposalActs
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.log.logDates
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.numbers
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.waitFor

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class CoachPicturesTest {
    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de")
    private val bengali = Phone(360, 800, language = "bn", night = true)
    private val germanLargeText = Phone(360, 800, language = "de", textScale = 2f)
    private val largeText = Phone(412, 915, textScale = 2f)
    private val small = Phone(360, 640)
    private val onItsSide = Phone(915, 412, night = true)
    private val wide = Phone(840, 900)

    private val legs = Routine("legs", "Legs", listOf(PlanLine("back-squat", List(3) { SetTarget(5, 100.0) }, restSeconds = 120)))
    private val arms = Routine("arms", "Arms", listOf(PlanLine("dumbbell-press"), PlanLine("leg-curl")))

    private val plan = """
        ## Big plan

        Your **legs** come back well. Two days are enough for *now*.

        - Big lifts first
        - Small lifts after them
          - Rest as long as you need

        | Day | Lift | Load |
        | --- | --- | --- |
        | Mon | Back Squat | 100 |
        | Thu | Dumbbell Press | 30 |

        1. Warm up with an empty bar.
        2. Add load in even steps, [as here](https://example.com).
    """.trimIndent()
    private val photo = hasContentDescription("Photo") or hasContentDescription("Foto") or hasContentDescription("ছবি")
    private val asked = question("q1", "How do I plan my week?", "2030-06-15T10:00:00", "big-photo")
    private val planned = answer("a1", plan, "2030-06-15T10:00:10", read = ReadLine.Workouts(count = 12, weeks = 4))
    private val again = question("q2", "And after that?", "2030-06-15T10:10:00")

    private val steps = listOf(
        ReadStep(Ability.ListRoutines, StepDetail.Routines(listOf("Legs", "Arms"))),
        ReadStep(Ability.ListWorkouts, StepDetail.Workouts(12, 4, planned.at.minusSeconds(28L * 86_400)..planned.at)),
        ReadStep(Ability.ListNotes, StepDetail.Notes(2)),
        ReadStep(Ability.MakeRoutine, StepDetail.OfMade(listOf(Made.OfRoutine(legs)))),
    )

    private val rows = listOf(
        ConversationRow("big", "How do I plan my week?", planned.at, ComesTo.Routines(2)),
        ConversationRow("answering", "What should I lift today?", planned.at.minusSeconds(3600), ComesTo.Answering),
        ConversationRow("draft", "A long question that does not fit into one line of a phone", planned.at.minusSeconds(86_400), ComesTo.Draft),
        ConversationRow("stopped", "", planned.at.minusSeconds(5L * 86_400), ComesTo.Stopped),
        ConversationRow("interrupted", "Is a deload due?", planned.at.minusSeconds(40L * 86_400), ComesTo.Interrupted),
        ConversationRow("words", "Small question", planned.at.minusSeconds(300L * 86_400), ComesTo.Words),
    )

    // An act of the field that cannot be taken is drawn half faded, and machines round such a colour differently.
    internal val all = listOf(
        talk("night", night, sameEverywhere = false),
        talk("day", day, sameEverywhere = false),
        talk("german", german, sameEverywhere = false),
        talk("bengali", bengali, sameEverywhere = false),
        talk("text-200", largeText, showsPhoto = false, sameEverywhere = false),
        talk("small", small, showsPhoto = false, sameEverywhere = false),
        talk("on-its-side", onItsSide, showsPhoto = false, sameEverywhere = false),
        talk("wide", wide, sameEverywhere = false),
        talk("working", day, listOf(asked, planned, again, late("", Standing.Working(Ability.ReadRecords))), sameEverywhere = false),
        talk("half-written", day, listOf(again, late("It goes on like this:\n\n- One\n- **Tw", Standing.Working(Ability.ListNotes))), sameEverywhere = false),
        talk("elsewhere", day, listOf(asked, planned, again, late("", Standing.WorkingElsewhere)), sameEverywhere = false),
        talk("cut-short", day, listOf(again, late("It goes on", Standing.CutShort)), sameEverywhere = false),
        talk("declined", night, listOf(again, late("", Standing.Declined)), sameEverywhere = false),
        talk("reading-back", day, List(3) { listOf(question("q$it", "Question $it", "2030-06-15T10:0$it:00"), planned.copy(id = "a$it")) }.flatten(), sameEverywhere = false) {
            onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollToIndex)).onLast().performTouchInput {
                down(center)
                repeat(10) { moveBy(Offset(0f, 40f)) }
                advanceEventTime(1000)
                up()
            }
        },

        talk("made-routines", day, listOf(again, late("Two routines are ready.", made = listOf(Made.OfRoutine(legs), Made.OfRoutine(arms)))), sameEverywhere = false),
        talk("made-others", night, listOf(again, late("Done.", made = others())), sameEverywhere = false),
        talk("no-photo", day, listOf(question("q3", "What is this?", "2030-06-15T10:00:00", "other-photo"), late("I cannot tell.")), sameEverywhere = false),
        alone("needs-account", day) {
            val conversation = TalkFake("Big talk", listOf(again, late("Your account has more.", needsAccount = true)))
            Alone(conversation, canSignIn = true, onSignIn = {})
        },

        talk("held-question", day, folder = "coach-over", sameEverywhere = false) { hold("How do I plan my week?") },
        talk("held-answer", day, folder = "coach-over", sameEverywhere = false) { hold("Big plan") },
        talk("selecting", day, folder = "coach-over", sameEverywhere = false) {
            hold("Big plan")
            act(hasText("Select text"))
        },
        talk("read", day, folder = "coach-over", sameEverywhere = false) { act(hasText("Read 12 workouts · 4 weeks")) },
        talk("read-german", german, folder = "coach-over", sameEverywhere = false) { act(hasText("12 Trainings", substring = true)) },
        talk("read-text-200", largeText, folder = "coach-over", sameEverywhere = false, showsPhoto = false) { act(hasText("Read 12 workouts · 4 weeks")) },
        talk("photo", night, folder = "coach-over", showsPhoto = false) {
            waitFor(photo)
            act(photo)
            waitFor(photo and hasNoClickAction())
        },
        alone("report", day) {
            ReportDialog(TextFieldState(), trouble = null, isSending = false, reportNumbers(), onSend = {}, onNo = {})
        },
        alone("report-text-200", largeText) {
            ReportDialog(TextFieldState("It adds up wrong."), ReportTrouble.NoConnection, isSending = false, reportNumbers(), onSend = {}, onNo = {})
        },
        alone("report-sending", night) {
            ReportDialog(TextFieldState("It adds up wrong."), ReportTrouble.NoConnection, isSending = true, reportNumbers(), onSend = {}, onNo = {})
        },
        alone("report-not-sent", german) {
            ReportDialog(TextFieldState("Das stimmt nicht."), ReportTrouble.NotTaken, isSending = false, reportNumbers(), onSend = {}, onNo = {})
        },
        alone("report-german-text-200", germanLargeText) {
            val words = remember { TextFieldState("Das stimmt nicht. ".repeat(130)) }
            ReportDialog(words, trouble = null, isSending = false, reportNumbers(), onSend = {}, onNo = {})
        },

        history("night", night),
        history("day", day),
        history("german", german),
        history("bengali", bengali),
        history("text-200", largeText),
        history("wide", wide),
        history("held", day, sameEverywhere = false) { act(hasText("Is a deload due?"), SemanticsActions.OnLongClick) },
        history("question", day, sameEverywhere = false) {
            act(hasText("Is a deload due?"), SemanticsActions.OnLongClick)
            act(hasText("Delete conversation"))
        },
        history("none", day, TalksFake()),
        history("none-german", german, TalksFake()),
        history("not-finished", night, TalksFake(rows.take(2), isWhole = false)),
        history("unread", day, TalksFake().also { it.reads = false }),

        field("greeting-night", night, sameEverywhere = false),
        field("greeting-german", german, sameEverywhere = false),
        field("greeting-text-200", largeText, sameEverywhere = false),
        field("sources", night, sameEverywhere = false) { act(hasContentDescription("Add photo")) },
        field("typed", night, typed = FieldFake("My program, 3 days a week", KeptPicture("big", pictureBytes()))),
        field("typed-day", day, typed = FieldFake("My program, 3 days a week", KeptPicture("big", pictureBytes()))),
        field("typed-long-text-200", largeText, typed = FieldFake("Big goal, small steps. ".repeat(12)), sameEverywhere = false),
        field("allowance", day, CoachCalls(onSend = { null }, refusal = CoachRefusal(CoachRefusal.Why.AllowanceUsed), onSignIn = {}), sameEverywhere = false),
        field("offline", day, CoachCalls(onSend = { null }, refusal = CoachRefusal(CoachRefusal.Why.Offline)), typed = FieldFake("What should Tuesday look like?"), sameEverywhere = false),
        field("update-text-200", largeText, CoachCalls(onSend = { null }, refusal = CoachRefusal(CoachRefusal.Why.Update), onUpdate = {}), typed = FieldFake("What should Tuesday look like?"), sameEverywhere = false),
        field("sign-in-german", german, CoachCalls(onSend = { null }, refusal = CoachRefusal(CoachRefusal.Why.SignIn), onSignIn = {}), typed = FieldFake("Was mache ich am Dienstag?"), sameEverywhere = false),
        field("account-changes", night, CoachCalls(CoachStands.AccountChanges, onSend = { null }), typed = FieldFake("What should Tuesday look like?"), sameEverywhere = false),
        field("absent", day, CoachCalls(CoachStands.Absent)),

        overWorkout("over-workout", day, loaded = photo),
        overWorkout("over-workout-text-200", largeText),
    )
    private val pictures = Pictures(all)

    private fun late(
        text: String,
        standing: Standing = Standing.Whole,
        made: List<Made> = emptyList(),
        needsAccount: Boolean = false,
    ) = answer("late", text, "2030-06-15T10:10:10", standing, read = null, made, needsAccount)

    private fun others() = listOf(
        Made.OfNote(Note("note", "Big goal", "Two days a week, and no pain in the knee.", "")),
        Made.OfMovement(Movement("split-squat", "Split Squat", Equipment.Dumbbell)),
    )

    private fun told(messages: List<Message>) = TalksFake(rows, mapOf("big" to TalkFake("Big talk", messages, steps = mapOf("a1" to steps))))
        .also { it.pictures["big-photo"] = pictureBytes() }

    private fun talk(
        name: String,
        phone: Phone,
        messages: List<Message> = listOf(asked, planned),
        folder: String = "coach",
        sameEverywhere: Boolean = true,
        showsPhoto: Boolean = asked in messages,
        lead: ComposeUiTest.() -> Unit = {},
    ) = room(folder, name, phone, told(messages), sameEverywhere, loaded = photo.takeIf { showsPhoto }) {
        openHistory()
        act(hasText("How do I plan my week?"))
        lead()
    }

    private fun history(
        name: String,
        phone: Phone,
        talks: TalksFake = told(listOf(asked, planned)),
        sameEverywhere: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ) = room("coach-history", name, phone, talks, sameEverywhere) {
        openHistory()
        lead()
    }

    private fun overWorkout(name: String, phone: Phone, loaded: SemanticsMatcher? = null) =
        room("coach", name, phone, told(listOf(asked, planned)), sameEverywhere = false, begins = true, loaded = loaded) {
            act(hasContentDescription("Coach"))
            act(hasContentDescription("History"))
            act(hasText("How do I plan my week?"))
        }

    // Before anything is said.
    private fun field(
        name: String,
        phone: Phone,
        calls: CoachCalls = CoachCalls(onSend = { null }),
        typed: FieldFake = FieldFake(),
        sameEverywhere: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val talks = TalksFake().also { it.typed[null] = typed }

        return room("coach-field", name, phone, talks, sameEverywhere, calls = calls, loaded = photo.takeIf { typed.picture != null }) {
            act(hasText("Coach"))
            lead()
        }
    }

    private fun ComposeUiTest.openHistory() {
        act(hasText("Coach"))
        act(hasContentDescription("History") or hasContentDescription("Verlauf") or hasContentDescription("ইতিহাস"))
    }

    private fun room(
        folder: String,
        name: String,
        phone: Phone,
        talks: TalksFake,
        sameEverywhere: Boolean = true,
        begins: Boolean = false,
        calls: CoachCalls = CoachCalls(onSend = { null }, onStop = {}, onKeepRoutines = {}),
        loaded: SemanticsMatcher? = null,
        lead: ComposeUiTest.() -> Unit,
    ): Picture {
        val program = ProgramFake(listOf(legs, arms))
        val rack = WorkoutFake(program)
        rack.time = Instant.parse("2030-06-15T12:00:00Z")

        return Picture(folder, name, phone, sameEverywhere = sameEverywhere, loaded = loaded, lead = lead) {
            val scope = rememberCoroutineScope()
            remember { if (begins) runBlocking { rack.start("legs") } }
            val work = remember { ProgramWork(program, scope) }
            val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
            val coach = Coach(talks.talks, remember { CoachWork(talks, scope) }, calls)

            WindmillTheme(Palette.Gym) {
                GymRoom(
                    menu = { IconButton(Design.drawable.exercise, "Gym", {}) },
                    Gym(program.program, work, workouts, coach = coach),
                )
            }
        }
    }

    // What the room does not ask for yet, for want of an account.
    private fun alone(name: String, phone: Phone, content: @Composable () -> Unit) =
        Picture("coach-over", name, phone, sameEverywhere = false) {
            WindmillTheme(Palette.Gym) {
                Surface(Modifier.fillMaxSize()) { Box(Modifier.systemBarsPadding()) { content() } }
            }
        }

    @Composable
    private fun reportNumbers() = numbers(ProgramFake(emptyList()).limits)

    @Composable
    private fun Alone(conversation: Conversation, canSignIn: Boolean, onSignIn: () -> Unit) {
        val items = remember { checkNotNull(Transcript().items(conversation, conversation.count, selecting = null, canSignIn)) }
        val limits = ProgramFake(emptyList()).limits
        val dates = logDates(LocalDate.parse("2030-06-15"))
        val reader = ProposalReader(ProgramFake(emptyList()).program, numbers(limits), dates)
        val proposals = ProposalPlace(reader, isWorkoutOpen = false, ProposalActs(isBusy = false, onReview = {}, onReject = {}))
        val acts = TranscriptActs({}, {}, {}, {}, {}, {}, proposals, onSignIn = onSignIn)

        TranscriptList(
            conversation,
            items,
            selecting = null,
            TalksFake().talks,
            dates,
            rememberLazyListState(),
            acts,
        )
    }

    private fun ComposeUiTest.act(
        on: SemanticsMatcher,
        what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>> = SemanticsActions.OnClick,
    ) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(what)).onLast().performSemanticsAction(what)
        waitForIdle()
    }

    private fun ComposeUiTest.hold(words: String) {
        onAllNodes(hasText(words)).onFirst().performTouchInput { longClick() }
        waitForIdle()
    }

    @Before
    fun `the phone has a camera`() =
        shadowOf(RuntimeEnvironment.getApplication().packageManager).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true)

    @Test
    fun `a conversation`() = pictures.assertUnchanged("coach")

    @Test
    fun `what lies over a conversation`() = pictures.assertUnchanged("coach-over")

    @Test
    fun `the field, and what stands over it`() = pictures.assertUnchanged("coach-field")

    @Test
    fun `every conversation`() = pictures.assertUnchanged("coach-history")
}
