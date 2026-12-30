package works.windmill.roadmap.coach

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.coach.Conversations
import works.windmill.coach.FieldKey
import works.windmill.coach.R as OfCoach
import works.windmill.coach.ReadStep
import works.windmill.coach.Talks
import works.windmill.coach.Worded
import works.windmill.design.words.Dates
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.coach.proposal.FoundProposal
import works.windmill.roadmap.coach.proposal.ProposalStanding
import works.windmill.roadmap.counted
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.stepTitle

private const val DOT = " · "

// The conversations about roadmaps as they stand.
interface RoadmapTalks : Talks<RoadmapPart> {
    // Those about the `current` roadmap stand first. Where `only` one is asked for there are no others.
    suspend fun conversations(current: String, only: String?): Conversations?

    // None of a conversation that is gone or cannot be read.
    suspend fun subject(conversation: String): ChatSubject?

    // One that was made in this conversation.
    suspend fun proposal(conversation: String, id: String): FoundProposal?
}

// What a conversation is about. Of a roadmap that is not on this phone there is no title.
sealed interface ChatSubject : Worded {
    data object EveryRoadmap : ChatSubject

    data class OfRoadmap(val id: String, val title: String?) : ChatSubject

    data class OfStep(val step: String, val name: String?, val roadmap: String, val title: String?) : ChatSubject

    // It was asked from the form of a new step, as one could on the iPhone.
    data class OfNewStep(val roadmap: String, val title: String?) : ChatSubject

    // Where one writes on in it.
    val field: FieldKey
        get() = when (this) {
            EveryRoadmap -> FieldKey()
            is OfRoadmap -> FieldKey(id)
            is OfStep -> FieldKey(roadmap, step)
            is OfNewStep -> FieldKey(roadmap)
        }

    // Among others, where a step's name alone would not say what it is.
    @Composable
    override fun words(): String = if (this is OfStep) stringResource(R.string.about_step, stepTitle(name)) else line()

    // In the conversation's own bar.
    @Composable
    fun line(): String = when (this) {
        EveryRoadmap -> stringResource(R.string.all_roadmaps)
        is OfRoadmap -> roadmapTitle(title)
        is OfStep -> stepTitle(name)
        is OfNewStep -> stringResource(R.string.new_step_of, roadmapTitle(title))
    }
}

// What Coach may read and do in a roadmap, as it says so while it does.
enum class Ability : Worded {
    ReadRoadmap,
    ReadSteps,
    FindSteps,
    ReadProgress,
    LookForProblems,
    ListRoadmaps,
    MarkStep,
    ChangeStep,
    AddStep,
    LinkSteps,
    Propose;

    @Composable
    override fun words(): String = stringResource(
        when (this) {
            ReadRoadmap -> R.string.reading_roadmap
            ReadSteps -> R.string.reading_some_steps
            FindSteps -> R.string.searching_roadmap
            ReadProgress -> R.string.reading_progress
            LookForProblems -> R.string.checking_roadmap
            ListRoadmaps -> R.string.reading_roadmaps
            MarkStep -> R.string.marking_a_step
            ChangeStep -> R.string.changing_a_step
            AddStep -> R.string.adding_a_step
            LinkSteps -> R.string.linking_two_steps
            Propose -> R.string.writing_a_proposal
        },
    )
}

// What an answer rests on, in one line.
sealed interface ReadLine : Worded {
    data class Roadmaps(val count: Int) : ReadLine

    // Without steps Coach read something else of it, such as how far it has come.
    data class OfRoadmap(val steps: Int, val hasPhoto: Boolean) : ReadLine

    @Composable
    override fun words(): String = when (this) {
        is Roadmaps -> stringResource(R.string.read_roadmaps, number(count))
        is OfRoadmap -> when {
            steps == 0 -> stringResource(if (hasPhoto) R.string.read_photo_and_roadmap else R.string.read_roadmap)
            else -> counted(if (hasPhoto) R.plurals.read_photo_and_steps else R.plurals.read_steps, steps)
        }
    }
}

// What a person knows by a name of its own among all that Coach may read of a step.
enum class ReadField { Description, Links, Subtasks, Requires, Opens }

sealed interface RoadmapReadStep : ReadStep {
    data class Roadmaps(val count: Int) : RoadmapReadStep

    // How many are done is none where Coach was not told of each step.
    data class OfRoadmap(val title: String?, val steps: Int, val done: Int?) : RoadmapReadStep

    data class OfStep(val name: String?, val fields: List<ReadField>) : RoadmapReadStep

    data class Progress(val done: Int) : RoadmapReadStep

    data class Found(val count: Int) : RoadmapReadStep

    data object Problems : RoadmapReadStep

    @Composable
    override fun title(): String = when (this) {
        is Roadmaps -> stringResource(R.string.your_roadmaps)
        is OfRoadmap -> roadmapTitle(title)
        is OfStep -> stepTitle(name)
        is Progress -> stringResource(R.string.your_progress)
        is Found -> stringResource(R.string.search_of_roadmap)
        Problems -> stringResource(R.string.problems_in_roadmap)
    }

    @Composable
    override fun detail(dates: Dates): String? = when (this) {
        is Roadmaps -> counted(R.plurals.count_of_roadmaps, count)
        is OfRoadmap -> when {
            steps == 0 -> stringResource(R.string.its_guides_and_kinds)
            done == null -> counted(R.plurals.count_of_steps, steps)
            else -> stringResource(
                R.string.steps_and_done,
                counted(R.plurals.steps_and_done_steps, steps),
                counted(R.plurals.steps_and_done_done, done),
            )
        }
        // Without one of these it read what the Board shows of the step.
        is OfStep -> fields.map { it.words() }.ifEmpty { listOf(stringResource(R.string.its_line_on_the_board)) }.joinToString(DOT)
        is Progress -> counted(R.plurals.count_of_steps_done, done)
        is Found -> counted(R.plurals.count_of_steps_found, count)
        Problems -> stringResource(R.string.loops_missing_links_smells)
    }
}

@Composable
private fun ReadField.words(): String = stringResource(
    when (this) {
        ReadField.Description -> R.string.description
        ReadField.Links -> R.string.links
        ReadField.Subtasks -> R.string.subtasks
        ReadField.Requires -> R.string.what_it_needs
        ReadField.Opens -> R.string.what_it_opens
    },
)

// What a conversation came to where Coach has proposed something: how much, and what became of it.
data class Proposed(val changes: Int, val standing: ProposalStanding) : Worded {
    @Composable
    override fun words(): String {
        val count = counted(OfCoach.plurals.count_of_changes, changes)
        val became = when (standing) {
            ProposalStanding.Waiting -> return count
            ProposalStanding.Outdated -> return stringResource(OfCoach.string.out_of_date)
            ProposalStanding.Applied -> OfCoach.string.proposal_applied
            ProposalStanding.Undone -> R.string.undone
            ProposalStanding.Rejected -> OfCoach.string.proposal_rejected
            ProposalStanding.Replaced -> OfCoach.string.proposal_replaced
        }

        return count + DOT + stringResource(became)
    }

    // What is deleted with its conversation. All else of it has been answered.
    val goes: Worded? get() = GoesWithIt(changes).takeIf { standing == ProposalStanding.Waiting }
}

private data class GoesWithIt(val changes: Int) : Worded {
    @Composable
    override fun words(): String =
        stringResource(if (changes == 1) R.string.it_goes else R.string.they_go, counted(OfCoach.plurals.suggested_changes, changes))
}
