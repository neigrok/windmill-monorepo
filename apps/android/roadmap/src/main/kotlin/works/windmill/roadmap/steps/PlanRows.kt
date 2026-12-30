package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.board.StateSymbol
import works.windmill.roadmap.colour
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.PlannedStep
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.stepTitle

// How much a plan brings: its steps, and whatever else there is any of.
@Composable
internal fun planCounts(plan: Plan): List<Pair<String, String>> = listOfNotNull(
    stringResource(R.string.steps) to number(plan.steps.count),
    (stringResource(R.string.branches) to number(plan.branches)).takeIf { plan.branches > 0 },
    (stringResource(R.string.already_done) to number(plan.done)).takeIf { plan.done > 0 },
    (stringResource(R.string.lines_kept_as_notes) to number(plan.notes)).takeIf { plan.notes > 0 },
)

// A step as it will stand once the plan is in.
@Composable
internal fun PlannedStepRow(step: PlannedStep, modifier: Modifier = Modifier) {
    val state = when (step.state) {
        StepState.UpNext -> R.string.up_next
        StepState.Locked -> R.string.locked
        StepState.Done -> R.string.steps_done
    }
    val says = stringResource(state)

    ListRow(
        RowWords(stepTitle(step.title)),
        modifier,
        voice = if (step.state == StepState.UpNext) RowVoice.Name else RowVoice.Quiet,
        place = RowPlace.Bare,
        lead = {
            Box(Modifier.size(24.dp).semantics { contentDescription = says }, Alignment.Center) {
                StateSymbol(step.state, step.hue.colour)
            }
        },
    )
}
