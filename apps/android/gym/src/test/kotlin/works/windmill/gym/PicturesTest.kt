package works.windmill.gym

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import java.time.LocalDate
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.coach.CoachPicturesTest
import works.windmill.gym.coach.notes.NotesPicturesTest
import works.windmill.gym.coach.proposal.ProposalPicturesTest
import works.windmill.gym.log.LogPicturesTest
import works.windmill.gym.nottaken.NotTakenPicturesTest
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutinePage
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.Training
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.WorkoutPicturesTest
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val legs = Routine(
        "legs",
        "Legs",
        listOf(
            PlanLine("back-squat", List(4) { SetTarget(5, 100.0) }, restSeconds = 120),
            PlanLine("dumbbell-press", listOf(SetTarget(10, 16.0), SetTarget(8, 18.0), SetTarget(6, 20.0)), restSeconds = 90),
            PlanLine("chin-up", List(3) { SetTarget(loadKg = -10.0) }),
            PlanLine("leg-curl"),
        ),
    )
    private val routines = listOf(
        legs,
        legs.copy(id = "arms", name = "Arms", lines = legs.lines.take(1)),
        legs.copy(id = "long", name = "Everything I can do at home without a rack", lines = legs.lines.take(3)),
    )

    private val lastTrained = mapOf(
        "legs" to LastTrained.DaysAgo(1),
        "arms" to LastTrained.DaysAgo(3),
        "long" to LastTrained.Never,
    )

    private val trainings = listOf(
        Training("late", LocalDate.of(2026, 10, 15), countOfSets = 13, countOfMovements = 4),
        Training("middle", LocalDate.of(2026, 10, 8), countOfSets = 13, countOfMovements = 4),
        Training("early", LocalDate.of(2025, 12, 4), countOfSets = 1, countOfMovements = 1),
    )
    private val lastSets = mapOf(
        "back-squat" to LastSet(100.0, 5, LastTrained.DaysAgo(8)),
        "chin-up" to LastSet(0.0, 8, LastTrained.DaysAgo(1)),
        "dumbbell-press" to LastSet(17.5, 10, LastTrained.DaysAgo(0)),
    )

    private val lostSet = RefusedChange("2", WhyRefused.WorkoutFinished, RefusedSet("Back Squat", Lift(102.5, 5)))

    private val night = Phone(412, 839, night = true)
    private val day = Phone(412, 839)
    private val german = Phone(360, 724, language = "de")
    private val bengali = Phone(360, 724, language = "bn", night = true)
    private val largeText = Phone(412, 839, textScale = 2f)
    private val wide = Phone(840, 852)

    private val squat = startsWith("Back Squat")

    private val all = listOf(
        list("night", night),
        list("day", day),
        list("german", german),
        list("bengali", bengali),
        list("text-200", largeText),
        list("wide", wide),
        Picture("list", "none", day) { Room(emptyList()) },
        refused("night", night),
        refused("bengali", bengali),
        refused("day", day, lostSet),
        refused("german-text-200", Phone(360, 724, language = "de", textScale = 2f), lostSet),
        list("menu", day, layers = 1) { act(hasText("Arms"), SemanticsActions.OnLongClick) },
        list("question", night, layers = 1) { askToDelete() },
        list("question-german", german, layers = 1) { askToDelete() },

        routine("night", night),
        routine("day", day),
        routine("german", german),
        routine("bengali", bengali),
        routine("text-200", largeText),
        routine("wide", wide),
        notHereYet("not-here-yet", day),
        notHereYet("not-here-yet-text-200", Phone(360, 724, language = "de", textScale = 2f)),
        notHereYet("not-here-yet-on-a-tablet", Phone(600, 852)),

        editor("night", night),
        editor("day", day),
        editor("german", german),
        editor("text-200", largeText),
        editor("history-german", german) { scrollToEnd() },
        editor("history-text-200", largeText) { scrollToEnd() },
        editor("menu", day, layers = 1) { act(squat, SemanticsActions.OnLongClick) },
        editor("dragged", day, layers = 1) {
            onNode(squat).performTouchInput {
                down(Offset(right - 20f, centerY))
                repeat(10) { moveBy(Offset(0f, 5f)) }
            }
        },
        Picture("editor", "log-not-read-yet", Phone(360, 724, language = "de", textScale = 2f), lead = { editLegs() }) {
            Room(routines.map { it.copy(lines = it.lines.take(1)) }, isLogRead = false)
        },
        editor("name-missing", day) { type("") },
        Picture("editor", "new", day, lead = { newRoutine() }) { Room(routines) },
        Picture("editor", "name-asked", night, lead = { newRoutine(); addSquat(); act(hasText("Save"), SemanticsActions.OnClick) }) {
            Room(routines)
        },

        picker("night", night),
        picker("day", day),
        picker("german", german),
        picker("text-200", largeText),
        picker("matches", day) { type("Press up") },
        picker("older-name", day) { type("underhand") },
        picker("log-not-read-yet", day, isLogRead = false),

        form("night", night, squat),
        form("day", day, squat),
        form("german", german, squat),
        form("bengali", bengali, squat),
        form("text-200", largeText, squat),
        form("german-text-200", Phone(320, 640, language = "de", textScale = 2f), startsWith("Dumbbell Press")),
        form("wrong", day, squat) { typeAt(3, "5000") },
        form("open-plan", day, startsWith("Leg Curl"), layers = 1),
        form("bodyweight", day, startsWith("Chin-up"), layers = 1),
        form("varied", night, startsWith("Dumbbell Press")) { act(hasText("16 × 10"), SemanticsActions.OnClick) },
        form("varied-german", german, startsWith("Dumbbell Press")) { act(hasText("16 × 10"), SemanticsActions.OnClick) },
        form("varied-text-200", largeText, startsWith("Dumbbell Press")) {
            act(hasText("16 × 10"), SemanticsActions.OnClick)
            onAllNodes(isRoot()).onFirst().performTouchInput { swipeUp() }
        },
    )
    private val pictures = Pictures(all)

    private fun list(name: String, phone: Phone, layers: Int = 0, lead: ComposeUiTest.() -> Unit = {}) =
        Picture("list", name, phone, layers = layers, lead = lead) { Room(routines) }

    private fun refused(name: String, phone: Phone, change: RefusedChange = RefusedChange("1", WhyRefused.WorkoutChanged)) =
        Picture("refused", name, phone, layers = 1) { Room(routines, change) }

    private fun routine(name: String, phone: Phone) =
        Picture("routine", name, phone, lead = { openLegs() }) { Room(routines) }

    private fun notHereYet(name: String, phone: Phone) = Picture("routine", name, phone) {
        val program = ProgramFake(emptyList(), isWhole = false)
        WindmillTheme(Palette.Gym) { RoutinePage(routine = null, program.program, program.limits, onEdit = {}, onBack = {}) }
    }

    private fun editor(name: String, phone: Phone, layers: Int = 0, lead: ComposeUiTest.() -> Unit = {}) =
        Picture("editor", name, phone, layers = layers, lead = { editLegs(); lead() }) { Room(routines) }

    private fun picker(name: String, phone: Phone, isLogRead: Boolean = true, lead: ComposeUiTest.() -> Unit = {}) = Picture(
        "picker",
        name,
        phone,
        lead = {
            editLegs()
            act(hasAddMovement, SemanticsActions.OnClick)
            lead()
        },
    ) { Room(routines.map { it.copy(lines = it.lines.take(3)) }, isLogRead = isLogRead) }

    private fun form(
        name: String,
        phone: Phone,
        line: SemanticsMatcher,
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ) = Picture(
        "form",
        name,
        phone,
        layers = layers,
        lead = { editLegs(); act(line, SemanticsActions.OnClick); lead() },
    ) { Room(routines) }

    private val hasAddMovement = hasText("Add movement") or hasText("Übung hinzufügen")

    private fun startsWith(words: String) = SemanticsMatcher("says $words…") { node ->
        node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it.startsWith(words) }
    }

    private fun ComposeUiTest.act(on: SemanticsMatcher, what: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>>) {
        onAllNodes(on).onFirst().performSemanticsAction(what)
        waitForIdle()
    }

    private fun ComposeUiTest.openLegs() = act(hasText("Legs"), SemanticsActions.OnClick)

    private fun ComposeUiTest.editLegs() {
        openLegs()
        val pencil = listOf("Edit", "Bearbeiten", "এডিট করুন").map { hasContentDescription(it) }.reduce(SemanticsMatcher::or)
        act(pencil, SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.scrollToEnd() {
        onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Delete routine") or hasText("Routine löschen"))
        waitForIdle()
    }

    private fun ComposeUiTest.newRoutine() = act(hasContentDescription("New routine"), SemanticsActions.OnClick)

    private fun ComposeUiTest.addSquat() {
        act(hasText("Add movement"), SemanticsActions.OnClick)
        act(hasText("Back Squat"), SemanticsActions.OnClick)
        act(hasText("Add"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.askToDelete() {
        act(hasText("Legs"), SemanticsActions.OnLongClick)
        act(hasText("Delete routine") or hasText("Routine löschen"), SemanticsActions.OnClick)
    }

    private fun ComposeUiTest.type(words: String) = typeAt(0, words)

    private fun ComposeUiTest.typeAt(field: Int, words: String) {
        onAllNodes(hasSetTextAction())[field].performTextReplacement(words)
        waitForIdle()
    }

    @Composable
    private fun Room(routines: List<Routine>, refused: RefusedChange? = null, isLogRead: Boolean = true) {
        val scope = rememberCoroutineScope()
        val store = remember {
            ProgramFake(
                routines,
                foremost = listOf("back-squat", "chin-up"),
                lastTrained = lastTrained,
                trainings = mapOf("legs" to trainings),
                lastSets = lastSets,
                isLogRead = isLogRead,
            )
        }
        val work = remember { ProgramWork(store, scope) }

        WindmillTheme(Palette.Gym) {
            GymRoom(menu = { IconButton(Design.drawable.exercise, "Gym", {}) }, Gym(store.program, work, refused = refused))
        }
    }

    @Test
    fun `the routines`() = pictures.assertUnchanged("list")

    @Test
    fun `what the account did not take`() = pictures.assertUnchanged("refused")

    @Test
    fun `a routine`() = pictures.assertUnchanged("routine")

    @Test
    fun `the editor`() = pictures.assertUnchanged("editor")

    @Test
    fun `the movements to choose from`() = pictures.assertUnchanged("picker")

    @Test
    fun `a movement's form`() = pictures.assertUnchanged("form")

    @Test
    fun `every picture of the gym is taken and none is left over`() {
        val ofCoach = CoachPicturesTest().all + ProposalPicturesTest().all + NotesPicturesTest().all

        Pictures(all + WorkoutPicturesTest().all + LogPicturesTest().all + NotTakenPicturesTest().all + ofCoach).assertComplete(heaviest = 9_300_000)
    }
}
