package works.windmill.roadmap.board

import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.AccessibilityManager
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalHapticFeedback
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.StepList
import works.windmill.roadmap.coach.CoachDoor
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.STANDS
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.steps.StepDraft

// What can be done to the steps of the open roadmap, whether by a ring, a swipe, a menu or TalkBack.
interface StepActs {
    // What stands in the foot beside the steps, where anything does.
    val door: FootDoor?

    fun open(step: String)

    fun showBoard()

    // The Graph has brought a step into its middle that it was asked for.
    fun found(step: String)

    // Whether it was ticked off a moment ago, or taken back. None where nobody has touched it.
    fun mark(step: String): Boolean?

    fun isLit(step: String): Boolean

    @Composable
    fun menu(row: StepRow, state: StepState): RowMenu
}

// Somebody else's steps are read.
class ReadersStepActs(override val door: FootDoor?, private val pages: RoadmapPages) : StepActs {
    override fun open(step: String) = pages.visit(step)

    override fun showBoard() = pages.showBoard()

    override fun found(step: String) = pages.found()

    override fun mark(step: String): Boolean? = null

    override fun isLit(step: String) = false

    @Composable
    override fun menu(row: StepRow, state: StepState) = RowMenu(main = null, others = emptyList(), deletion = null)
}

// All that a person can do to the steps of their own.
class OwnStepActs(
    val roadmap: OpenRoadmap,
    private val pages: RoadmapPages,
    val work: RoadmapWork,
    val coach: CoachDoor?,
    private val scope: CoroutineScope,
    private val haptics: HapticFeedback,
    private val patience: AccessibilityManager?,
) : StepActs {
    override val door get() = coach

    fun change(step: String, change: StepChange) = work.change(roadmap.id, step, change)

    override fun open(step: String) {
        work.settle()
        pages.visit(step)
    }

    fun complete(step: String) {
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        work.complete(roadmap.id, step, stands)
    }

    // A person who needs longer to act on what passes has told Android so.
    private val stands: Duration
        get() {
            val usual = STANDS.inWholeMilliseconds
            return (patience?.calculateRecommendedTimeoutMillis(usual, containsControls = true) ?: usual).milliseconds
        }

    fun takeBack(step: String) = work.takeBack(roadmap.id, step)

    fun reset(step: String) {
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        work.reset(roadmap.id, step)
    }

    fun leadsInto(opened: OpenedRoadmap) = opened.leads && opened.id != roadmap.id && !pages.open.leadsHere(opened.id)

    fun goInto(opened: String) {
        work.settle()
        pages.goInto(opened)
    }

    fun begin(after: String? = null, title: String = "") {
        if (!roadmap.takesSteps) {
            work.refuse(Refusal.Full)
            return
        }

        scope.launch {
            val id = work.minted { newStepId(roadmap.id) } ?: return@launch
            pages.startStep(StepDraft(NewStep(id, roadmap.id, title, requires = listOfNotNull(after))))
        }
    }

    fun chooseRoadmap(step: String) = pages.openListAlone(step, StepList.Roadmap)

    fun edit(step: String) {
        pages.openDetails(step)
    }

    // On the Graph itself there is nothing to lead to.
    val leadsToGraph get() = !pages.open.isGraph

    fun openInGraph(step: String) = pages.showGraph(step)

    // The Board has nothing to stand still for that was ticked off elsewhere.
    override fun showBoard() {
        work.settle()
        pages.showBoard()
    }

    override fun found(step: String) {
        if (step in work.made) work.lightMade()
        pages.found()
    }

    override fun mark(step: String) = work.mark(step)

    override fun isLit(step: String) = step in work.lit

    @Composable
    override fun menu(row: StepRow, state: StepState) = rowMenu(row, state, this)

    fun choose(step: String) {
        work.settle()
        pages.choose(step)
    }

    fun askToDelete(step: String) = work.askAboutStep(roadmap.id, step)
}

@Composable
fun stepActs(roadmap: OpenRoadmap, pages: RoadmapPages, room: Roadmap) = OwnStepActs(
    roadmap,
    pages,
    room.work,
    room.coach?.let { CoachDoor(it, pages, roadmap.id) },
    rememberCoroutineScope(),
    LocalHapticFeedback.current,
    LocalAccessibilityManager.current,
)
