package works.windmill.gym.coach

import android.content.pm.PackageManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.doubleClick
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
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachRefusal
import works.windmill.coach.CoachStands
import works.windmill.coach.ComesTo
import works.windmill.coach.ConversationRow
import works.windmill.coach.FieldFake
import works.windmill.coach.FieldKey
import works.windmill.coach.KeptPicture
import works.windmill.coach.Message
import works.windmill.coach.Read
import works.windmill.coach.Standing
import works.windmill.coach.TalkFake
import works.windmill.coach.TalkWork
import works.windmill.coach.field.pictureBytes
import works.windmill.coach.moment
import works.windmill.coach.question
import works.windmill.coach.read
import works.windmill.coach.told
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.raiseKeyboard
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
    private val said = moment("2030-06-15T10:00:10")
    private val asked = question("q1", "How do I plan my week?", "2030-06-15T10:00:00", "big-photo")
    private val planned = answer("a1", plan, "2030-06-15T10:00:10", read = ReadLine.Workouts(count = 12, weeks = 4))
    private val held = CoachRefusal(CoachRefusal.Why.AllowanceHeld)
    private val usedToday = CoachRefusal(CoachRefusal.Why.DayUsed, LocalDate.parse("2030-06-16"))
    private val usedThisMonth = CoachRefusal(CoachRefusal.Why.MonthUsed, LocalDate.parse("2030-07-01"))
    private val again = question("q2", "And after that?", "2030-06-15T10:10:00")

    private val steps = listOf(
        GymStep(Ability.ListRoutines, StepDetail.Routines(listOf("Legs", "Arms"))),
        GymStep(Ability.ListWorkouts, StepDetail.Workouts(12, 4, said.minusSeconds(28L * 86_400)..said)),
        GymStep(Ability.ListNotes, StepDetail.Notes(2)),
        GymStep(Ability.MakeRoutine, StepDetail.OfMade(listOf(Made.OfRoutine(legs)))),
    )

    private val rows = listOf(
        ConversationRow("big", "How do I plan my week?", said, ComesTo.Made(CameTo.Routines(2))),
        ConversationRow("answering", "What should I lift today?", said.minusSeconds(3600), ComesTo.Answering),
        ConversationRow("draft", "A long question that does not fit into one line of a phone", said.minusSeconds(86_400), ComesTo.Draft),
        ConversationRow("stopped", "", said.minusSeconds(5L * 86_400), ComesTo.Stopped),
        ConversationRow("interrupted", "Is a deload due?", said.minusSeconds(40L * 86_400), ComesTo.Interrupted),
        ConversationRow("words", "Small question", said.minusSeconds(300L * 86_400), ComesTo.Words),
    )

    // An act of the field that cannot be taken is drawn half faded, and machines round such a colour differently.
    internal val all = listOf(
        talk("night", night, layers = 1),
        talk("day", day, layers = 1),
        talk("german", german, layers = 1),
        talk("bengali", bengali, layers = 1),
        talk("text-200", largeText, showsPhoto = false, layers = 1),
        talk("small", small, showsPhoto = false, layers = 1),
        talk("on-its-side", onItsSide, showsPhoto = false, layers = 1),
        talk("wide", wide, layers = 1),
        talk("working", day, listOf(asked, planned, again, late("", Standing.Working(Ability.ReadRecords))), layers = 1),
        talk("half-written", day, listOf(again, late("It goes on like this:\n\n- One\n- **Tw", Standing.Working(Ability.ListNotes))), layers = 1),
        talk("elsewhere", day, listOf(asked, planned, again, late("", Standing.WorkingElsewhere)), layers = 1),
        talk("cut-short", day, listOf(again, late("It goes on", Standing.CutShort)), layers = 1),
        talk("declined", night, listOf(again, late("", Standing.Declined)), layers = 1),
        talk("reading-back", day, List(3) { listOf(question("q$it", "Question $it", "2030-06-15T10:0$it:00"), planned.copy(id = "a$it")) }.flatten(), layers = 1) {
            onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollToIndex)).onLast().performTouchInput {
                down(center)
                repeat(10) { moveBy(Offset(0f, 40f)) }
                advanceEventTime(1000)
                up()
            }
        },

        talk("made-routines", day, listOf(again, late("Two routines are ready.", made = listOf(Made.OfRoutine(legs), Made.OfRoutine(arms)))), layers = 1),
        talk("made-others", night, listOf(again, late("Done.", made = others())), layers = 1),
        talk("no-photo", day, listOf(question("q3", "What is this?", "2030-06-15T10:00:00", "other-photo"), late("I cannot tell.")), layers = 1),
        talk("held-question", day, folder = "coach-over", layers = 1) { hold("How do I plan my week?") },
        talk("held-answer", day, folder = "coach-over", layers = 1) { hold("Big plan") },
        talk("selecting", day, folder = "coach-over", layers = 1) {
            hold("Big plan")
            act(hasText("Select text"))
        },
        talk("read", day, folder = "coach-over", layers = 1) { act(hasText("Read 12 workouts · 4 weeks")) },
        talk("read-german", german, folder = "coach-over", layers = 1) { act(hasText("12 Trainings", substring = true)) },
        talk("read-text-200", largeText, folder = "coach-over", layers = 1, showsPhoto = false) { act(hasText("Read 12 workouts · 4 weeks")) },
        talk("photo", night, folder = "coach-over", showsPhoto = false) {
            waitFor(photo)
            act(photo)
            waitFor(photo and hasNoClickAction())
        },
        talk("photo-near", day, folder = "coach-over", showsPhoto = false) {
            waitFor(photo)
            act(photo)
            waitFor(photo and hasNoClickAction())
            onNode(photo).performTouchInput { doubleClick() }
            waitForIdle()
        },
        history("night", night),
        history("day", day),
        history("german", german),
        history("bengali", bengali),
        history("text-200", largeText),
        history("wide", wide),
        history("held", day, layers = 1) { act(hasText("Is a deload due?"), SemanticsActions.OnLongClick) },
        history("question", day, layers = 1) {
            act(hasText("Is a deload due?"), SemanticsActions.OnLongClick)
            act(hasText("Delete conversation"))
        },
        history("none", day, TalksFake()),
        history("none-german", german, TalksFake()),
        history("not-finished", night, TalksFake(rows.take(2), isWhole = false)),
        history("unread", day, TalksFake().also { it.reads = false }),

        field("greeting-night", night, layers = 1),
        field("greeting-german", german, layers = 1),
        field("greeting-text-200", largeText, layers = 1),
        field("sources", night, layers = 1) { act(hasContentDescription("Add photo")) },
        field("typed", night, typed = FieldFake("My program, 3 days a week", KeptPicture("big", pictureBytes()))),
        field("typed-day", day, typed = FieldFake("My program, 3 days a week", KeptPicture("big", pictureBytes()))),
        field("typed-long-text-200", largeText, typed = FieldFake("Big goal, small steps. ".repeat(12)), layers = 1),
        field("allowance", day, CoachCalls(onSend = { _, _ -> null }, refusal = CoachRefusal(CoachRefusal.Why.AllowanceUsed), onSignIn = {}), layers = 1),
        field("offline", day, CoachCalls(onSend = { _, _ -> null }, refusal = CoachRefusal(CoachRefusal.Why.Offline)), typed = FieldFake("What should Tuesday look like?"), layers = 1),
        field("held", night, CoachCalls(onSend = { _, _ -> null }, refusal = held, onSignIn = {}), layers = 1),
        field("held-bengali", bengali, CoachCalls(onSend = { _, _ -> null }, refusal = held, onSignIn = {}), layers = 1),
        field("shared-german-text-200", germanLargeText, CoachCalls(onSend = { _, _ -> null }, refusal = usedToday), layers = 1),
        field("shared-typing-german-text-200", germanLargeText, CoachCalls(onSend = { _, _ -> null }, refusal = usedThisMonth), layers = 1) { raiseKeyboard(300) },
        field("needs-connection", day, CoachCalls(isOffline = true, onSend = { _, _ -> null }), layers = 1),
        field("update-text-200", largeText, CoachCalls(onSend = { _, _ -> null }, refusal = CoachRefusal(CoachRefusal.Why.Update), onUpdate = {}), typed = FieldFake("What should Tuesday look like?"), layers = 1),
        field("sign-in-german", german, CoachCalls(onSend = { _, _ -> null }, refusal = CoachRefusal(CoachRefusal.Why.SignIn), onSignIn = {}), typed = FieldFake("Was mache ich am Dienstag?"), layers = 1),
        field("account-changes", night, CoachCalls(CoachStands.AccountChanges, onSend = { _, _ -> null }), typed = FieldFake("What should Tuesday look like?"), layers = 1),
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

    private fun told(messages: List<Message<GymPart>>) = TalksFake(rows, mapOf("big" to TalkFake("Big talk", messages, steps = mapOf("a1" to steps))))
        .also { it.pictures["big-photo"] = pictureBytes() }

    private fun talk(
        name: String,
        phone: Phone,
        messages: List<Message<GymPart>> = listOf(asked, planned),
        folder: String = "coach",
        layers: Int = 0,
        showsPhoto: Boolean = asked in messages,
        lead: ComposeUiTest.() -> Unit = {},
    ) = room(folder, name, phone, told(messages), layers, loaded = photo.takeIf { showsPhoto }) {
        openHistory()
        act(hasText("How do I plan my week?"))
        lead()
    }

    private fun history(
        name: String,
        phone: Phone,
        talks: TalksFake = told(listOf(asked, planned)),
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = room("coach-history", name, phone, talks, layers) {
        openHistory()
        lead()
    }

    private fun overWorkout(name: String, phone: Phone, loaded: SemanticsMatcher? = null) =
        room("coach", name, phone, told(listOf(asked, planned)), layers = 1, begins = true, loaded = loaded) {
            act(hasContentDescription("Coach"))
            act(hasContentDescription("History"))
            act(hasText("How do I plan my week?"))
        }

    // Before anything is said.
    private fun field(
        name: String,
        phone: Phone,
        calls: CoachCalls = CoachCalls(onSend = { _, _ -> null }),
        typed: FieldFake = FieldFake(),
        layers: Int = 0,
        lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit = {},
    ): Picture {
        val talks = TalksFake().also { it.typed[FieldKey()] = typed }

        return room("coach-field", name, phone, talks, layers, calls = calls, loaded = photo.takeIf { typed.picture != null }) {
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
        layers: Int = 0,
        begins: Boolean = false,
        calls: CoachCalls = CoachCalls(onSend = { _, _ -> null }, onStop = {}),
        loaded: SemanticsMatcher? = null,
        lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit,
    ): Picture {
        val program = ProgramFake(listOf(legs, arms))
        val rack = WorkoutFake(program)
        rack.time = Instant.parse("2030-06-15T12:00:00Z")

        return Picture(folder, name, phone, layers = layers, loaded = loaded, lead = lead) {
            val scope = rememberCoroutineScope()
            remember { if (begins) runBlocking { rack.start("legs") } }
            val work = remember { ProgramWork(program, scope) }
            val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
            val asks = remember { TalkWork(talks, scope) }
            val coach = Coach(talks.talks, asks, remember { CoachWork(talks, scope) }, calls, onKeep = {})

            WindmillTheme(Palette.Gym) {
                GymRoom(
                    menu = { IconButton(Design.drawable.exercise, "Gym", {}) },
                    Gym(program.program, work, workouts, coach = coach),
                )
            }
        }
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
