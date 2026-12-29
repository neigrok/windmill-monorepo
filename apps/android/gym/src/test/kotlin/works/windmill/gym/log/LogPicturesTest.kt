package works.windmill.gym.log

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
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class LogPicturesTest {
    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de")
    private val bengali = Phone(360, 800, language = "bn", night = true)
    private val largeText = Phone(412, 915, textScale = 2f)
    private val small = Phone(360, 640)
    private val onItsSide = Phone(915, 412, night = true)
    private val wide = Phone(840, 900)

    internal val all = listOf(
        log("night", night),
        log("day", day),
        log("german", german),
        log("bengali", bengali),
        log("text-200", largeText),
        log("small", small),
        log("on-its-side", onItsSide),
        log("wide", wide),
        log("unsent-night", night, unsent()),
        log("unsent-day", day, unsent()),
        log("unsent-german", german, unsent()),
        log("unsent-text-200", largeText, unsent()),
        log("empty", day, LogFake(ProgramFake(emptyList()), isEmpty = true)),
        log("unread", night, before = LogFake::lose),
        log("workout-menu", night, sameEverywhere = false) { act(hasText("Lower B"), SemanticsActions.OnLongClick) },
        log("weigh-in-menu", day, sameEverywhere = false) { act(hasText("82.4 kg"), SemanticsActions.OnLongClick) },
        log("discard", night, sameEverywhere = false) {
            act(hasText("Lower B"), SemanticsActions.OnLongClick)
            act(hasText("Discard workout"))
        },
        log("delete-weigh-in", day, sameEverywhere = false) {
            act(hasText("82.4 kg"), SemanticsActions.OnLongClick)
            act(hasText("Delete weigh-in"))
        },

        workout("night", night),
        workout("day", day),
        workout("german", german),
        workout("text-200", largeText),
        workout("small", small),
        workout("on-its-side", onItsSide),
        workout("menu", day, sameEverywhere = false) { act(says("More")) },
        workout("closed-itself", day, of = "Free workout"),
        workout("unsent-night", night, unsent()),
        workout("unsent-german", german, unsent()),
        workout("unsent-text-200", largeText, unsent()),
        workout("unsent-closed", day, unsent(), of = "Free workout"),
        workout("fix-set", night, sameEverywhere = false) { act(says("Set 2, logged, 105 kilograms, 5 reps, +5 over plan")) },
        workout("delete-set", night, sameEverywhere = false) {
            act(says("Set 2, logged, 105 kilograms, 5 reps, +5 over plan"), SemanticsActions.OnLongClick)
            act(hasText("Delete set"))
        },

        record("night", night),
        record("day", day),
        record("german", german),
        record("text-200", largeText),
        record("small", small),
        record("on-its-side", onItsSide),
        record("read", night) { chart("Earlier workout") },
        record("window", day, sameEverywhere = false) { act(says("Window")) },
        record("all", day) {
            act(says("Window"))
            act(hasText("All"))
        },
        record("best-before", day, movement = "Dumbbell Press", of = "Upper A"),
        record("no-estimate", night, movement = "Leg Curl"),
        record("nothing", day, movement = "Chin-up"),

        bodyweight("night", night),
        bodyweight("day", day),
        bodyweight("german", german, menu = "Körpergewicht", weight = "82,4 kg"),
        bodyweight("text-200", largeText),
        bodyweight("on-its-side", onItsSide),

        log("weigh-in-night", night, folder = "weigh-in", sameEverywhere = false) { weigh() },
        log("weigh-in-day", day, folder = "weigh-in", sameEverywhere = false) { weigh("82.4") },
        log("weigh-in-german", german, folder = "weigh-in", sameEverywhere = false) { weigh("82,4", "Wiegen") },
        log("weigh-in-text-200", largeText, folder = "weigh-in", sameEverywhere = false) { weigh("82.4") },
        log("weigh-in-small", small, folder = "weigh-in", sameEverywhere = false) { weigh("82.4") },
        log("weigh-in-on-its-side", onItsSide, folder = "weigh-in", sameEverywhere = false) { weigh("82.4") },
        log("fault", night, folder = "weigh-in", sameEverywhere = false) {
            weigh("8")
            onNode(hasSetTextAction()).performImeAction()
        },
        log("correction", day, folder = "weigh-in", sameEverywhere = false) { act(hasText("82.4 kg")) },
        log("day-night", night, folder = "weigh-in", sameEverywhere = false) { pickDay() },
        log("day-german", german, folder = "weigh-in", sameEverywhere = false) { pickDay("Wiegen", "Datum") },
        // Two shades lie over one another, and by day another processor may round both.
        log("day-text-200", Phone(412, 915, night = true, textScale = 2f), folder = "weigh-in", sameEverywhere = false) { pickDay() },
        log("day-small", small, folder = "weigh-in", sameEverywhere = false) { pickDay() },
        log("day-on-its-side", onItsSide, folder = "weigh-in", sameEverywhere = false) { pickDay() },
    )
    private val pictures = Pictures(all)

    private fun unsent() = LogFake(ProgramFake(emptyList()), unsent = setOf("legs", "upper", "closed"))

    private fun log(
        name: String,
        phone: Phone,
        store: LogFake = LogFake(ProgramFake(emptyList())),
        folder: String = "log",
        sameEverywhere: Boolean = true,
        before: (LogFake) -> Unit = {},
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val program = ProgramFake(emptyList())
        val rack = WorkoutFake(program)

        return Picture(
            folder,
            name,
            phone,
            sameEverywhere = sameEverywhere,
            lead = {
                act(hasText("The log") or hasText("Protokoll") or hasText("লগ"))
                lead()
            },
        ) {
            val scope = rememberCoroutineScope()
            remember { before(store) }
            val programWork = remember { ProgramWork(program, scope) }
            val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
            val logs = Logs(store.log, remember { LogWork(store, scope) })

            WindmillTheme(Palette.Gym) {
                GymRoom(menu = { IconButton(Design.drawable.exercise, "Gym", {}) }, Gym(program.program, programWork, workouts, logs))
            }
        }
    }

    private fun workout(
        name: String,
        phone: Phone,
        store: LogFake = LogFake(ProgramFake(emptyList())),
        of: String = "Lower B",
        sameEverywhere: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ) = log(name, phone, store, folder = "workout", sameEverywhere = sameEverywhere) {
        act(hasText(of))
        lead()
    }

    private fun record(
        name: String,
        phone: Phone,
        movement: String = "Back Squat",
        of: String = "Lower B",
        sameEverywhere: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ) = log(name, phone, folder = "record", sameEverywhere = sameEverywhere) {
        act(hasText(of))
        act(hasText(movement))
        lead()
    }

    private fun bodyweight(name: String, phone: Phone, menu: String = "Bodyweight", weight: String = "82.4 kg") =
        log(name, phone, folder = "bodyweight") {
            act(hasText(weight), SemanticsActions.OnLongClick)
            act(hasText(menu))
        }

    private fun says(words: String) = SemanticsMatcher("says $words") { node ->
        words in node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
    }

    private fun ComposeUiTest.act(
        on: SemanticsMatcher,
        what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>> = SemanticsActions.OnClick,
    ) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(what)).onFirst().performSemanticsAction(what)
        waitForIdle()
    }

    private fun ComposeUiTest.chart(action: String) {
        onNode(says("Estimated strength chart")).performCustomAccessibilityActionWithLabel(action)
        waitForIdle()
    }

    private fun ComposeUiTest.weigh(typed: String? = null, button: String = "Weigh in") {
        act(says(button) or hasText(button))
        typed?.let { onNode(hasSetTextAction()).performTextReplacement(it) }
        waitForIdle()
    }

    private fun ComposeUiTest.pickDay(button: String = "Weigh in", date: String = "Date") {
        weigh(button = button)
        act(hasText(date))
    }

    @Test
    fun `the log`() = pictures.assertUnchanged("log")

    @Test
    fun `a workout that is over`() = pictures.assertUnchanged("workout")

    @Test
    fun `a movement's record`() = pictures.assertUnchanged("record")

    @Test
    fun `the bodyweight`() = pictures.assertUnchanged("bodyweight")

    @Test
    fun `a weigh-in`() = pictures.assertUnchanged("weigh-in")
}
