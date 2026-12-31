package works.windmill.gym.nottaken

import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performSemanticsAction
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.Gym
import works.windmill.gym.GymRoom
import works.windmill.gym.log.LogFake
import works.windmill.gym.log.LogWork
import works.windmill.gym.log.Logs
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.sharing.sharesNothing
import works.windmill.gym.workout.WorkoutFake
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class NotTakenPicturesTest {
    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de", textScale = 2f)

    private val program = ProgramFake(emptyList())
    private val fake = NotTakenFake(program)

    private val overlap = fake.legs("overlap", WhyNotTaken.Overlap, Remedy.Fix)
    private val open = fake.legs("open", WhyNotTaken.AccountWorkoutOpen, Remedy.KeepAsFinished, finishedAt = null)
    private val missed = fake.setsOfLegs("missed", WhyNotTaken.SetsMissed, Remedy.Retry)
    private val discarded = fake.setsOfLegs("discarded", WhyNotTaken.WorkoutDiscarded, Remedy.Retry)
    private val missing = fake.legs("missing", WhyNotTaken.MovementGone, Remedy.Fix, listOf(fake.squats(12, 5), fake.missing(12, 30)))
    private val unnamed = fake.legs("unnamed", WhyNotTaken.Other("invalid"), Remedy.Fix)
    private val late = listOf(fake.squats(14, 5), fake.curls(14, 43))
    private val outside = fake
        .legs("outside", WhyNotTaken.Undated(setOf("leg-curl 2 at 14")), Remedy.Fix, late, finishedAt = fake.at(14, 45))
        .copy(startedAt = fake.at(14, 0))

    internal val all = listOf(
        head("one-night", night, listOf(overlap)),
        head("more-day", day, listOf(overlap, missed)),
        head("one-german-text-200", german, listOf(overlap)),

        list("night", night),
        list("day", day),
        list("german-text-200", german),

        inspect("night", night, open),
        inspect("day", day, overlap),
        inspect("sets-night", night, missed),
        inspect("code-day", day, unnamed),
        inspect("german-text-200", german, open),
        inspect("discard-sets", day, missed, layers = 1) {
            act(says("More"))
            act(hasText("Discard 2 sets"))
        },

        fix("night", night, outside),
        fix("day", day, missing),
        fix("german-text-200", german, outside),
        fix("outside-german-text-200", german, outside) { onNode(hasScrollToIndexAction()).performScrollToIndex(8) },
        fix("set", night, missing, layers = 1) { act(says("Set 1, logged, 50")) },
        fix("day-german-text-200", german, outside, layers = 1) { onAllNodes(hasText("22. Okt."))[0].performClick() },
        // In large text the time is typed. The dial of ordinary text is Material's, and two processors draw it more than a step apart.
        fix("time-german-text-200", german, overlap, layers = 1) { act(hasText("12:00")) },
    )
    private val pictures = Pictures(all)

    private fun head(name: String, phone: Phone, waiting: List<NotTakenWorkout>) = picture("not-taken-head", name, phone, waiting)

    private fun list(name: String, phone: Phone) = picture("not-taken-list", name, phone, listOf(open, overlap, missed, discarded)) {
        act(hasText("4 ", substring = true))
    }

    private fun inspect(
        name: String,
        phone: Phone,
        workout: NotTakenWorkout,
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = picture("not-taken", name, phone, listOf(workout), layers) {
        act(hasText("Legs · ", substring = true) or hasText("Legs ·", substring = true))
        lead()
    }

    private fun fix(
        name: String,
        phone: Phone,
        workout: NotTakenWorkout,
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = inspect(name, phone, workout, layers) {
        act(hasText("Fix workout") or hasText("Training korrigieren"))
        lead()
    }.let { Picture("not-taken-fix", name, phone, layers = layers, lead = it.lead, content = it.content) }

    private fun picture(
        folder: String,
        name: String,
        phone: Phone,
        waiting: List<NotTakenWorkout>,
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = Picture(
        folder,
        name,
        phone,
        layers = layers,
        lead = {
            act(hasText("The log") or hasText("Protokoll"))
            lead()
        },
    ) {
        val scope = rememberCoroutineScope()
        val store = remember { NotTakenFake(program, waiting) }
        val rack = remember { WorkoutFake(program) }
        val log = remember { LogFake(program) }
        val gym = Gym(
            program.program,
            remember { ProgramWork(program, scope) },
            Workouts(rack.open, remember { WorkoutWork(rack, scope) }, rack.isRead),
            Logs(log.log, remember { LogWork(log, scope) }, remember { sharesNothing(scope) }),
            notTaken = store.notTaken(remember { NotTakenWork(store, scope) }),
        )

        WindmillTheme(Palette.Gym) { GymRoom(menu = { IconButton(Design.drawable.exercise, "Gym", {}) }, gym) }
    }

    private fun says(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    private fun ComposeUiTest.act(on: SemanticsMatcher) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(SemanticsActions.OnClick)).onFirst().performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    @Test
    fun `what was not taken, over the log`() = pictures.assertUnchanged("not-taken-head")

    @Test
    fun `all that was not taken`() = pictures.assertUnchanged("not-taken-list")

    @Test
    fun `a workout that was not taken`() = pictures.assertUnchanged("not-taken")

    @Test
    fun `a workout that is put right`() = pictures.assertUnchanged("not-taken-fix")
}
