package works.windmill.gym.coach.proposal

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performSemanticsAction
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.coach.moment
import works.windmill.gym.coach.Author
import works.windmill.gym.coach.Change
import works.windmill.gym.coach.ChangeKind
import works.windmill.gym.coach.ChangedValue
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.NotApplied
import works.windmill.gym.coach.OutdatedBy
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.Sides
import works.windmill.gym.coach.Verdict
import works.windmill.gym.coach.heavier
import works.windmill.gym.coach.proposal
import works.windmill.gym.routines.SetTarget
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ProposalPicturesTest {
    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de")
    private val bengali = Phone(360, 800, language = "bn", night = true)
    private val largeText = Phone(412, 915, textScale = 2f)
    private val wide = Phone(840, 900)
    private val tall = Phone(412, 2200, night = true)
    private val narrow = Phone(320, 960, textScale = 2f)

    private val moved = Change(ChangeKind.Moved, "chin-up", listOf(ChangedValue.Place(Sides.Changed(2, 1))))
    private val removed = Change(
        ChangeKind.Removed,
        "leg-curl",
        listOf(ChangedValue.CountOfSets(Sides.Gone(3)), ChangedValue.Reps(Sides.Gone(12)), ChangedValue.Load(Sides.Gone(25.0))),
    )
    private val added = Change(
        ChangeKind.Added,
        "dumbbell-press",
        listOf(ChangedValue.CountOfSets(Sides.New(3)), ChangedValue.Reps(Sides.New(null)), ChangedValue.Load(Sides.New(16.0))),
    )
    private val heavy = proposal(
        "heavy",
        changes = listOf(moved, heavier("back-squat"), removed, added),
        unchanged = 1,
        madeAt = moment("2030-06-15T18:42:00"),
    )

    private val everyKind = proposal(
        "every",
        changes = listOf(
            Change(ChangeKind.Renamed, null, listOf(ChangedValue.Name(Sides.Changed("Legs", "Big legs")))),
            moved,
            heavier("back-squat"),
            Change(
                ChangeKind.Retargeted,
                "dumbbell-press",
                listOf(
                    ChangedValue.OfSet(1, Sides.Same(SetTarget(10, 16.0))),
                    ChangedValue.OfSet(2, Sides.Changed(SetTarget(8, 18.0), SetTarget(6, 20.0))),
                    ChangedValue.OfSet(3, Sides.New(SetTarget(null, null))),
                ),
            ),
            Change(
                ChangeKind.Retargeted,
                "chin-up",
                listOf(
                    ChangedValue.Target(Sides.Changed(emptyList(), List(3) { SetTarget(10) })),
                    ChangedValue.Load(Sides.Changed(5.0, null)),
                    ChangedValue.Rest(Sides.Changed(90, 120)),
                ),
            ),
            removed,
            added,
            Change(ChangeKind.Added, "gone-movement", listOf(ChangedValue.Target(Sides.New(List(3) { SetTarget(5, 50.0) })), ChangedValue.Rest(Sides.New(null)))),
        ),
        unchanged = 2,
    )
    private val changedAlone = everyKind.changes.filter { it.kind == ChangeKind.Retargeted }
    private val ofWorkout = heavy.copy(
        id = ProposalId.OfWorkout("now"),
        target = ProposalTarget.OfWorkout("workout"),
        changes = listOf(heavier("back-squat")),
        countOfChanges = 1,
    )
    private val removal = proposal(
        "removal",
        "Arms",
        isRemoval = true,
        author = Author.Agent("Claude"),
        madeAt = moment("2030-06-15T18:42:00"),
        lastDoneAt = moment("2030-06-03T18:00:00"),
    )

    internal val all = listOf(
        card("night", night),
        card("day", day),
        card("german", german),
        card("bengali", bengali),
        card("text-200", largeText),
        card("wide", wide),
        card("opened", day) { act(hasText("2 more changes")) },
        card("rejected", day, heavy.copy(standing = ProposalStanding.Decided(Verdict.Dismiss))),
        card("applied-here", day, heavy.copy(standing = ProposalStanding.Decided(Verdict.Apply), isUnanswered = true)),
        card("out-of-date", day, heavy.copy(standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged))),
        card("removal", day, removal),
        card("not-applied", day, heavy.copy(notApplied = NotApplied.Settled)),
        card("applying", night, layers = 1) { rig ->
            runBlocking { rig.talks.slowly.lock() }
            act(hasText("Apply"))
        },
        picture("proposal-card", "two-over-the-workout", night, CoachRig(listOf(ofWorkout, heavy.copy(changes = listOf(moved))), isTraining = true)) {
            act(hasContentDescription("Coach"))
            openTalk()
        },

        review("night", night),
        review("day", day),
        review("german", german),
        review("bengali", bengali),
        review("text-200", narrow, everyKind.copy(changes = changedAlone, countOfChanges = changedAlone.size)),
        review("wide", wide),
        review("every-kind", tall, everyKind),
        review("not-applied", day, heavy.copy(author = Author.Agent("Claude"), notApplied = NotApplied.Settled)),
        review("out-of-date", day, heavy.copy(author = Author.Agent(null), standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged))),
        review("removal", day, removal),
        review("removal-question", day, removal, layers = 1) { act(hasText("Remove")) },
        review("removal-question-german", german, removal, layers = 1) { act(hasText("Entfernen")) },
        review("gone", day),

        routines("night", night),
        routines("german", german),
    )
    private val pictures = Pictures(all)

    private fun card(
        name: String,
        phone: Phone,
        of: Proposal = heavy,
        layers: Int = 0,
        lead: ComposeUiTest.(CoachRig) -> Unit = {},
    ): Picture {
        val rig = CoachRig(listOf(of))

        return picture("proposal-card", name, phone, rig, layers) {
            act(hasText("Coach"))
            openTalk()
            lead(rig)
        }
    }

    private fun review(
        name: String,
        phone: Phone,
        of: Proposal = heavy.copy(author = Author.Agent("Claude")),
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val waiting = of.copy(standing = ProposalStanding.Waiting)
        val rig = CoachRig(emptyList(), tools = listOf(waiting))

        return picture("proposal", name, phone, rig, layers) {
            act(hasText(" · ", substring = true))
            if (name == "gone") rig.talks.propose(emptyList()) else rig.talks.change(of)
            waitForIdle()
            lead()
        }
    }

    private fun routines(name: String, phone: Phone): Picture {
        val late = proposal("late", "Arms", author = Author.Agent("Claude"), standing = ProposalStanding.Outdated(OutdatedBy.RoutineChanged))

        return picture("proposal", "rows-$name", phone, CoachRig(emptyList(), tools = listOf(heavy, late))) {}
    }

    private fun picture(
        folder: String,
        name: String,
        phone: Phone,
        rig: CoachRig,
        layers: Int = 0,
        lead: ComposeUiTest.() -> Unit,
    ) = Picture(folder, name, phone, layers = layers, lead = lead) { rig.Room() }

    private fun ComposeUiTest.openTalk() {
        act(hasContentDescription("History") or hasContentDescription("Verlauf") or hasContentDescription("ইতিহাস"))
        act(hasText("Big talk"))
    }

    private fun ComposeUiTest.act(on: SemanticsMatcher) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(SemanticsActions.OnClick)).onLast().performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    @Test
    fun `a proposal's card`() = pictures.assertUnchanged("proposal-card")

    @Test
    fun `the review of a proposal, and its row over the routines`() = pictures.assertUnchanged("proposal")
}
