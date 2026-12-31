package works.windmill.gym.workout

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import java.time.Duration
import java.time.LocalDate
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.coach.CoachCalls
import works.windmill.coach.TalkWork
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.coach.Coach
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.coach.TalksFake
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class WorkoutPicturesTest {
    private val squats = PlanLine("back-squat", List(4) { SetTarget(5, 100.0) }, restSeconds = 120)
    private val chinUps = PlanLine("chin-up", listOf(SetTarget(8, -10.0), SetTarget(8, -10.0), SetTarget()), restSeconds = 90)
    private val presses = PlanLine("dumbbell-press", listOf(SetTarget(10, 16.0), SetTarget(8, 18.0), SetTarget(6, 20.0)))
    private val upper = Routine("upper", "Upper A", listOf(squats, chinUps, presses, PlanLine("leg-curl")))
    private val routines = listOf(upper, upper.copy(id = "lower", name = "Lower B", lines = listOf(squats)))

    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de")
    private val bengali = Phone(360, 800, language = "bn", night = true)
    private val largeText = Phone(412, 915, textScale = 2f)
    private val small = Phone(360, 640)
    private val onItsSide = Phone(915, 412, night = true)
    private val wide = Phone(840, 900)

    private val loggedSquats = List(2) { LoggedSet("squat $it", it + 1, Lift(100.0, 5), isSent = it == 0) }
    private val lifted = Lift(12.5, 8)
    private val receipt = Receipt(
        "workout 1",
        "Upper A",
        endedEarly = false,
        minutes = 56,
        countOfSets = 15,
        volumeKg = 4978.0,
        record = WorkoutFake.best,
        lines = listOf(
            ReceiptLine(
                "Chin-up",
                listOf(lifted, Lift(10.0, 8), Lift(10.0, 8)),
                changes = listOf(PlanChange.OneSet(1, SetTarget(8, 10.0), SetTarget(8, 12.5))),
            ),
            ReceiptLine("Back Squat", List(4) { Lift(100.0, 5) }, comparison = Comparison.LastTime(List(4) { Lift(97.5, 5) })),
            ReceiptLine("Dumbbell Press", List(3) { Lift(18.0, 8) }, listOf(PlanChange.Added, PlanChange.Rest(90, 120))),
            ReceiptLine("Leg Curl", emptyList(), comparison = Comparison.Planned(List(3) { SetTarget(10) })),
        ),
        saving = Saving.Offered,
        isFirst = false,
    )

    internal val all = listOf(
        rack("night", night),
        rack("day", day),
        rack("german", german),
        rack("bengali", bengali),
        rack("text-200", largeText),
        rack("text-130", Phone(412, 915, textScale = 1.3f)),
        rack("small", small),
        rack("on-its-side", onItsSide),
        rack("on-its-side-day", Phone(915, 412)),
        rack("wide", wide),
        rack("menu", day, layers = 1) { act(hasText("Upper A")) },
        rack("discard", night, layers = 1) { askToDiscard("Upper A", "Discard workout") },
        rack("discard-german", german, layers = 1) { askToDiscard("Upper A", "Training verwerfen") },
        rack("movement-menu", night, at = "chin-up", layers = 1) { act(hasText("Chin-up")) },
        rack("movement-menu-logged", day, layers = 1) { act(hasText("Back Squat")) },
        rack("signed", night, at = "chin-up"),
        rack("signed-german", german, at = "chin-up"),
        rack("pair", day, at = "dumbbell-press"),
        rack("open", day, at = "leg-curl"),
        rack("typing", night, layers = 1) { type("Load", "102.5") },
        rack("typing-small", small, layers = 1) { type("Load", "102.5") },
        rack("typing-reps-small", small, layers = 1) { type("Reps", "12") },
        rack("typing-on-its-side", onItsSide, layers = 1) { type("Load", "102.5") },
        rack("rest-reached", day, rested = 130),
        rack("not-read", day, before = { it.unread += "leg-curl"; it.planned("leg-curl", SetTarget(8)) }, at = "leg-curl"),
        rack("first-time", day, before = { it.lastTime.clear(); it.planned("leg-curl", SetTarget(8)) }, at = "leg-curl"),
        rack("nothing-chosen", day, before = { it.open = Workout("workout 1", null, it.time, null, it.closesAt(it.time), emptyList(), front(null)) }),
        rack("no-longer-open", day, during = { it.open = null }),
        rack("unread", night, before = { it.open = null; it.isRead = false }) { act(hasText("Workout")) },
        rack("noted-night", night, during = ::noted),
        rack("noted-day", day, during = ::noted),
        rack("noted-german-text-200", Phone(360, 800, language = "de", textScale = 2f), during = ::noted),
        rack("many-sets", small, before = { it.logged("back-squat", 9, "Single-Arm Half-Kneeling Landmine Press") }),

        sets("night", night),
        sets("day", day),
        sets("german", german),
        sets("text-200", largeText),
        sets("one-open", night) { act(startsWith("Set 1")) },
        sets("rest", day, layers = 1) { act(hasText("Rest")) },
        sets("last-lift", day, last = LastSet(-7.5, 8, LastTrained.DaysAgo(8))) { act(startsWith("Set 3")) },
        sets("last-lift-german", german, last = LastSet(-7.5, 8, LastTrained.DaysAgo(8))) { act(startsWith("Satz 3")) },

        rack("fix-set-night", night, folder = "sheet") { act(startsWith("Set 1, logged")) },
        rack("fix-set-day", day, folder = "sheet") { act(startsWith("Set 1, logged")) },
        rack("fix-set-german", german, folder = "sheet") { act(startsWith("Satz 1, eingetragen")) },
        rack("fix-set-noted", night, folder = "sheet", during = ::noted) { act(startsWith("Set 1, logged")) },
        rack("fix-set-noted-german", german, folder = "sheet", during = ::noted) { act(startsWith("Satz 1, eingetragen")) },
        rack("fix-set-text-200", largeText, folder = "sheet") { act(startsWith("Set 1, logged")) },
        rack("fix-set-on-its-side", onItsSide, folder = "sheet") { act(startsWith("Set 1, logged")) },
        rack("list-night", night, folder = "sheet") { act(startsWith("This workout")) },
        rack("list-day", day, folder = "sheet") { act(startsWith("This workout")) },
        rack("list-german", german, folder = "sheet") { act(startsWith("Dieses Training")) },
        rack("list-text-200", largeText, folder = "sheet") { act(startsWith("This workout")) },

        rack("list-off-night", night, folder = "sheet", notice = off) { act(startsWith("This workout")) },
        rack("list-off-german", german, folder = "sheet", notice = off) { act(startsWith("Dieses Training")) },
        rack("list-off-text-200", largeText, folder = "sheet", notice = off) { act(startsWith("This workout")) },

        rack("question-night", night, notice = asked),
        rack("long-name-text-200", Phone(320, 640, textScale = 2f), during = {
            it.open = it.open?.copy(routine = "Ganzkörperkrafttraining am Montag")
        }),
        rack("question-day", day, notice = asked),
        rack("question-german", german, notice = asked),
        rack("question-text-200", largeText, notice = asked),
        rack("question-small", small, notice = asked),
        rack("question-on-its-side", onItsSide, notice = asked),
        rack("question-nothing-chosen", day, notice = asked, before = {
            it.open = Workout("workout 1", null, it.time, null, it.closesAt(it.time), emptyList(), front(null))
        }),

        rack("next", day, folder = "next", before = ::twoLeft) { fromList("This workout", "Add movement") },
        rack("next-german", german, folder = "next", before = ::twoLeft) { fromList("Dieses Training", "Übung hinzufügen") },
        rack("swap", night, folder = "next", at = "chin-up", before = ::twoLeft) {
            act(hasText("Chin-up"))
            act(hasText("Swap movement"))
        },
        first("written-program", day),
        first("written-program-night", night),
        first("written-program-german", german),
        rack("form", day, folder = "next", before = ::twoLeft) {
            act(hasText("Back Squat"))
            act(hasText("Edit movement"))
        },

        receipt("night", night),
        receipt("day", day) { act(isToggleable()) },
        receipt("german", german),
        receipt("bengali", bengali),
        receipt("text-200", largeText),
        receipt("small", small),
        receipt("on-its-side", onItsSide),
        receipt("ended-early", night, receipt.copy(endedEarly = true, minutes = 3, countOfSets = 1, record = null, saving = Saving.None)),
        receipt("routine-changed", day, receipt.copy(saving = Saving.RoutineChanged)),
        receipt("only-here", night, receipt.copy(isFirst = true, record = estimated)),
        receipt("only-here-german", german, receipt.copy(isFirst = true, record = mostReps, minutes = 84)),
        receipt("without-coach", day, hasCoach = false),
        receipt("not-read", day, given = null),

        hidden("night", night),
        hidden("day", day),
        hidden("german", german),
        hidden("text-200", largeText),
        hidden("wide", wide),
        hidden("menu", day, layers = 1) { act(hasText("Lower B"), SemanticsActions.OnLongClick) },
        hidden("start", night, before = { it.open = null }) { act(hasText("Upper A")) },
        hidden("start-german", german, before = { it.open = null }) { act(hasText("Upper A")) },
    )
    private val pictures = Pictures(all)

    private val asked get() = WorkoutNotice(isAsked = true, isOff = false, onAsked = {}, onShow = {}, onDecline = {})
    private val off get() = WorkoutNotice(isAsked = false, isOff = true, onAsked = {}, onShow = {}, onDecline = {})

    private val estimated get() = Record(RecordKind.OneRepMax, "Back Squat", Lift(100.0, 5), 116.7, 114.0, LocalDate.of(2030, 6, 1))
    private val mostReps get() = Record(RecordKind.RepsAtLoad, "Chin-up", Lift(12.5, 10), 10.0, 8.0, LocalDate.of(2029, 12, 3))

    private fun front(movement: String?) = Place(movement, isHidden = false)

    // Thirty-two minutes in, after two squats, of which this phone alone has the last.
    private fun WorkoutFake.begin(at: String = "back-squat", rested: Long = 97, isHidden: Boolean = false) {
        val movements = upper.lines.map { walked(it, if (it.movement == "back-squat") loggedSquats else emptyList()) }
        val began = time - Duration.ofSeconds(32 * 60 + 10)
        open = Workout("workout 1", "Upper A", began, time - Duration.ofSeconds(rested), closesAt(time), movements, Place(at, isHidden))
    }

    private fun WorkoutFake.replace(walked: WorkoutMovement) {
        open = open!!.copy(movements = open!!.movements.map { if (it.id == walked.id) walked else it })
    }

    // So that there are movements to choose.
    private fun twoLeft(store: WorkoutFake) {
        store.open = store.open!!.copy(movements = store.open!!.movements.take(2))
    }

    private fun noted(store: WorkoutFake) {
        val notes = listOf("Belt on, felt light", "Left knee came in on the last two reps, so stay at this load for one more week")
        val sets = loggedSquats.mapIndexed { at, set -> set.copy(note = notes[at]) }
        store.replace(store.walked(squats, sets, store.open!!.movements.first().movement))
    }

    private fun WorkoutFake.planned(movement: String, set: SetTarget) = replace(walked(PlanLine(movement, List(3) { set })))

    private fun WorkoutFake.logged(movement: String, count: Int, name: String) {
        val walked = open!!.movement(movement)!!
        val sets = List(count) { LoggedSet("set $it", it + 1, Lift(100.0, 5)) }
        replace(walked(walked.plan, sets, walked.movement.copy(name = name)))
    }

    private fun rack(
        name: String,
        phone: Phone,
        folder: String = "rack",
        at: String = "back-squat",
        rested: Long = 97,
        layers: Int = 0,
        notice: WorkoutNotice? = null,
        before: (WorkoutFake) -> Unit = {},
        during: (WorkoutFake) -> Unit = {},
        last: Map<String, LastSet> = emptyMap(),
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val program = ProgramFake(routines, foremost = listOf("back-squat", "chin-up"), lastSets = last)
        val store = WorkoutFake(program)

        // What lies over a page has a shade that another processor may round otherwise.
        return Picture(
            folder,
            name,
            phone,
            layers = if (folder == "sheet") 1 else layers,
            lead = {
                during(store)
                waitForIdle()
                lead()
            },
        ) {
            remember {
                store.begin(at, rested)
                before(store)
            }
            Room(program, store, notice)
        }
    }

    private fun sets(name: String, phone: Phone, layers: Int = 0, last: LastSet? = null, lead: ComposeUiTest.() -> Unit = {}) =
        rack(name, phone, folder = "sets", at = "chin-up", layers = layers, last = last?.let { mapOf("chin-up" to it) }.orEmpty()) {
            act(hasText("Chin-up"))
            act(hasText("Edit sets") or hasText("Sätze bearbeiten"))
            lead()
        }

    // Somebody's first workout, in a gym where Coach can be asked.
    private fun first(name: String, phone: Phone): Picture {
        val program = ProgramFake(emptyList())
        val store = WorkoutFake(program)

        return Picture("next", name, phone, lead = { act(hasText("Add movement") or hasText("Übung hinzufügen")) }) {
            remember { store.open = Workout("workout 1", null, store.time, null, store.closesAt(store.time), emptyList(), front(null)) }
            Room(program, store, hasCoach = true)
        }
    }

    private fun receipt(
        name: String,
        phone: Phone,
        given: Receipt? = receipt,
        hasCoach: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val program = ProgramFake(routines)
        val store = WorkoutFake(program)

        return Picture(
            "receipt",
            name,
            phone,
            lead = {
                act(hasText("Finish") or hasText("Beenden") or hasText("শেষ করুন"))
                lead()
            },
        ) {
            remember { store.begin() }
            Room(program, FinishedAs(given, store), hasCoach = hasCoach)
        }
    }

    // Whatever was logged, this is what it came to.
    private class FinishedAs(private val given: Receipt?, val store: WorkoutFake) : WorkoutStore by store {
        override suspend fun receipt(workout: String) = given
    }

    private fun hidden(
        name: String,
        phone: Phone,
        layers: Int = 0,
        before: (WorkoutFake) -> Unit = {},
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val program = ProgramFake(routines)
        val store = WorkoutFake(program)

        return Picture("under-way", name, phone, layers = layers, lead = lead) {
            remember {
                store.begin(isHidden = true)
                before(store)
            }
            Room(program, store)
        }
    }

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    private fun ComposeUiTest.act(
        on: SemanticsMatcher,
        what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>> = SemanticsActions.OnClick,
    ) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(what)).onFirst().performSemanticsAction(what)
        waitForIdle()
    }

    private fun ComposeUiTest.type(label: String, words: String) {
        onNode(hasSetTextAction() and startsWith(label)).performTextReplacement(words)
        waitForIdle()
    }

    private fun ComposeUiTest.askToDiscard(workout: String, discard: String) {
        act(hasText(workout))
        act(hasText(discard))
    }

    private fun ComposeUiTest.fromList(list: String, add: String) {
        act(startsWith(list))
        act(hasText(add))
    }

    @Composable
    private fun Room(program: ProgramFake, store: WorkoutStore, notice: WorkoutNotice? = null, hasCoach: Boolean = false) {
        val fake = if (store is FinishedAs) store.store else store as WorkoutFake
        val scope = rememberCoroutineScope()
        val programWork = remember { ProgramWork(program, scope) }
        val work = remember { WorkoutWork(store, scope) }
        val coach = remember { TalksFake().let { Coach(it.talks, TalkWork(it, scope), CoachWork(it, scope), CoachCalls()) } }

        WindmillTheme(Palette.Gym) {
            GymRoom(
                menu = { IconButton(Design.drawable.exercise, "Gym", {}) },
                Gym(program.program, programWork, Workouts(fake.open, work, fake.isRead, onKeep = {}), coach = coach.takeIf { hasCoach }),
                notice,
            )
        }
    }

    @Test
    fun `the rack`() = pictures.assertUnchanged("rack")

    @Test
    fun `the sets of a movement`() = pictures.assertUnchanged("sets")

    @Test
    fun `the sheets`() = pictures.assertUnchanged("sheet")

    @Test
    fun `the movements to choose from`() = pictures.assertUnchanged("next")

    @Test
    fun `the receipt`() = pictures.assertUnchanged("receipt")

    @Test
    fun `a workout seen from outside`() = pictures.assertUnchanged("under-way")
}
