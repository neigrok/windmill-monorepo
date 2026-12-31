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
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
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
import works.windmill.gym.sharing.LinkSeat
import works.windmill.gym.sharing.LinkTrouble
import works.windmill.gym.sharing.LinkWork
import works.windmill.gym.sharing.LinksFake
import works.windmill.gym.sharing.WorkoutSharing
import works.windmill.gym.sharing.sharesNothing
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.waitUntilSo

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
        log("night", night, unsent("upper")),
        log("day", day, unsent("upper")),
        log("german", german, unsent("upper")),
        log("bengali", bengali, unsent("upper")),
        log("text-200", largeText, unsent("upper")),
        log("small", small, unsent("upper")),
        log("on-its-side", onItsSide),
        log("wide", wide, unsent("upper")),
        log("empty", day, LogFake(ProgramFake(emptyList()), isEmpty = true)),
        log("unread", night, before = LogFake::lose),
        log("syncing-night", night, LogFake(ProgramFake(emptyList()), isWhole = false), layers = 1),
        log("syncing-german-text-200", Phone(360, 800, language = "de", textScale = 2f), LogFake(ProgramFake(emptyList()), isWhole = false), layers = 1),
        log("workout-menu", night, layers = 1) { act(hasText("Lower B"), SemanticsActions.OnLongClick) },
        log("weigh-in-menu", day, layers = 1) { act(hasText("82.4\u00A0kg"), SemanticsActions.OnLongClick) },
        log("discard", night, layers = 1) {
            act(hasText("Lower B"), SemanticsActions.OnLongClick)
            act(hasText("Discard workout"))
        },
        log("delete-weigh-in", day, layers = 1) {
            act(hasText("82.4\u00A0kg"), SemanticsActions.OnLongClick)
            act(hasText("Delete weigh-in"))
        },

        workout("night", night, unsent("legs")),
        workout("day", day),
        workout("german", german, unsent("legs")),
        workout("text-200", largeText, unsent("legs")),
        workout("small", small),
        workout("on-its-side", onItsSide),
        workout("menu", day, layers = 1) { act(says("More")) },
        workout("closed-itself", day, of = "Free workout"),
        workout("fix-set", night, layers = 1) { act(says("Set 2, logged, 105 kilograms, 5 reps, +5 over plan")) },
        workout("delete-set", night, layers = 1) {
            act(says("Set 2, logged, 105 kilograms, 5 reps, +5 over plan"), SemanticsActions.OnLongClick)
            act(hasText("Delete set"))
        },

        link("get-day", day),
        link("signed-out", night, LinkSeat()),
        link("live-night", night) { getLink() },
        link("live-day", day) { getLink() },
        link("live-german", german, share = "Dieses Training teilen") { getLink("Link erstellen") },
        link("live-bengali", bengali, share = "এই ওয়ার্কআউট শেয়ার করুন") { getLink("লিংক নিন") },
        link("live-text-200", largeText) { getLink() },
        link("live-small", small) { getLink() },
        link("live-on-its-side", onItsSide) { getLink() },
        link("copied", night) {
            getLink()
            act(hasText("Copy link"))
            waitUntilSo("the button shows a check") { onAllNodes(says("Copy link")).fetchSemanticsNodes().isNotEmpty() }
        },
        link("dead", day) {
            getLink()
            act(hasText("Revoke the link"))
        },
        link("not-made", day, trouble = LinkTrouble.NoConnection) { getLink() },

        record("night", night),
        record("day", day),
        record("german", german),
        record("text-200", largeText),
        record("small", small),
        record("on-its-side", onItsSide),
        record("read", night) { chart("Earlier workout") },
        record("window", day, layers = 1) { act(says("Window")) },
        record("all", day) {
            act(says("Window"))
            act(hasText("All"))
        },
        record("best-before", day, movement = "Dumbbell Press", of = "Upper A"),
        record("no-estimate", night, movement = "Leg Curl"),
        record("nothing", day, movement = "Chin-up"),

        bodyweight("night", night),
        bodyweight("day", day),
        bodyweight("german", german, menu = "Körpergewicht", weight = "82,4\u00A0kg"),
        bodyweight("text-200", largeText),
        bodyweight("on-its-side", onItsSide),

        log("weigh-in-night", night, folder = "weigh-in", layers = 1) { weigh() },
        log("weigh-in-day", day, folder = "weigh-in", layers = 1) { weigh("82.4") },
        log("weigh-in-german", german, folder = "weigh-in", layers = 1) { weigh("82,4", "Wiegen") },
        log("weigh-in-text-200", largeText, folder = "weigh-in", layers = 1) { weigh("82.4") },
        log("weigh-in-small", small, folder = "weigh-in", layers = 1) { weigh("82.4") },
        log("weigh-in-on-its-side", onItsSide, folder = "weigh-in", layers = 1) { weigh("82.4") },
        log("fault", night, folder = "weigh-in", layers = 1) {
            weigh("8")
            onNode(hasSetTextAction()).performImeAction()
        },
        log("correction", day, folder = "weigh-in", layers = 1) { act(hasText("82.4\u00A0kg")) },
        log("day-night", night, folder = "weigh-in", layers = 2) { pickDay() },
        log("day-german", german, folder = "weigh-in", layers = 2) { pickDay("Wiegen", "Datum") },
        // Two shades lie over one another, and by day another processor may round both.
        log("day-text-200", Phone(412, 915, night = true, textScale = 2f), folder = "weigh-in", layers = 2) { pickDay() },
        log("day-small", small, folder = "weigh-in", layers = 2) { pickDay() },
        log("day-on-its-side", onItsSide, folder = "weigh-in", layers = 2) { pickDay() },
    )
    private val pictures = Pictures(all)

    private fun unsent(workout: String) = LogFake(ProgramFake(emptyList()), unsent = setOf(workout))

    private fun log(
        name: String,
        phone: Phone,
        store: LogFake = LogFake(ProgramFake(emptyList())),
        folder: String = "log",
        layers: Int = 0,
        before: (LogFake) -> Unit = {},
        sharing: (CoroutineScope) -> WorkoutSharing = ::sharesNothing,
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val program = ProgramFake(emptyList())
        val rack = WorkoutFake(program)

        return Picture(
            folder,
            name,
            phone,
            layers = layers,
            lead = {
                act(hasText("The log") or hasText("Protokoll") or hasText("লগ"))
                lead()
            },
        ) {
            val scope = rememberCoroutineScope()
            remember { before(store) }
            val programWork = remember { ProgramWork(program, scope) }
            val workouts = Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead, onKeep = {})
            val logs = Logs(store.log, remember { LogWork(store, scope) }, remember { sharing(scope) })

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
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = log(name, phone, store, folder = "workout", layers = layers) {
        act(hasText(of))
        lead()
    }

    // Of the log's own Friday, so the link ends in November.
    private fun link(
        name: String,
        phone: Phone,
        seat: LinkSeat = LinkSeat("John Doe"),
        share: String = "Share this workout",
        trouble: LinkTrouble? = null,
        lead: ComposeUiTest.() -> Unit = {},
    ) = log(
        name,
        phone,
        folder = "workout-link",
        layers = 1,
        sharing = { scope ->
            val links = LinksFake(Instant.parse("2026-11-22T12:00:00Z")).also { it.trouble = trouble }
            WorkoutSharing(LinkWork(links, scope), seat)
        },
    ) {
        act(hasText("Lower B"))
        act(says(share))
        lead()
    }

    private fun ComposeUiTest.getLink(words: String = "Get a link") = act(hasText(words))

    private fun record(
        name: String,
        phone: Phone,
        movement: String = "Back Squat",
        of: String = "Lower B",
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = log(name, phone, folder = "record", layers = layers) {
        act(hasText(of))
        act(hasText(movement))
        lead()
    }

    private fun bodyweight(name: String, phone: Phone, menu: String = "Bodyweight", weight: String = "82.4\u00A0kg") =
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
    fun `the link of a workout`() = pictures.assertUnchanged("workout-link")

    @Test
    fun `a movement's record`() = pictures.assertUnchanged("record")

    @Test
    fun `the bodyweight`() = pictures.assertUnchanged("bodyweight")

    @Test
    fun `a weigh-in`() = pictures.assertUnchanged("weigh-in")
}
