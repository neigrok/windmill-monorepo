package works.windmill.roadmap.steps

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import works.windmill.design.R as Design
import works.windmill.design.acts.SearchField
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.chosenGround
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.board.StateSymbol
import works.windmill.roadmap.board.Windows
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.ChoiceStep
import works.windmill.roadmap.kept.LinkedSide
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.stepTitle

// Past this many steps the foot has a search.
private const val FIND_IS_NEEDED = 8

// The steps that this one can follow, or that can follow it, each ticked where it does. A tap links it or takes that back at
// once. Those that would close a loop are folded away, and only told of.
@Composable
fun LinkedSteps(
    step: String,
    side: LinkedSide,
    roadmap: OpenRoadmap,
    work: RoadmapWork,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val typed = rememberTextFieldState()
    val words = typed.text.toString().trim()
    var isUnfolded by rememberSaveable { mutableStateOf(false) }

    // Those that were linked as the list was opened lead it, and stay there whatever is ticked.
    var leading by rememberSaveable { mutableStateOf<List<String>?>(null) }
    var offered by remember { mutableStateOf<Windows<ChoiceStep>?>(null) }
    var looping by remember { mutableStateOf<Windows<PlacedStep>?>(null) }

    LaunchedEffect(roadmap, words) {
        val page = roadmap.page(step) ?: return@LaunchedEffect onBack()
        val first = leading ?: when (side) {
            LinkedSide.Requires -> page.requires
            LinkedSide.Opens -> page.opens
        }.map { it.row.id }
        leading = first

        roadmap.choices(step, side, words, first)?.let {
            offered = Windows(it.offered)
            looping = Windows(it.looping)
        }
    }

    val title = when (side) {
        LinkedSide.Requires -> R.string.requires
        LinkedSide.Opens -> R.string.opens
    }
    val tick = { other: String, isLinked: Boolean ->
        val change = when (side) {
            LinkedSide.Requires -> StepChange.Require(other, isLinked)
            LinkedSide.Opens -> StepChange.Open(other, isLinked)
        }
        work.change(roadmap.id, step, change)
    }

    RoomPage(
        bar = { TopBar(stringResource(title), lead = { BackButton(onBack) }) },
        foot = {
            if (roadmap.counts.total > FIND_IS_NEEDED) Foot { SearchField(typed, stringResource(R.string.find_a_step)) }
        },
        snackbar = snackbar,
    ) { inside ->
        val steps = offered ?: return@RoomPage
        val loops = looping ?: return@RoomPage
        if (steps.count + loops.count == 0 && words.isNotEmpty()) {
            Middle(inside) { StatePage(Design.drawable.search, stringResource(R.string.no_steps_match, words)) }
            return@RoomPage
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            items(steps.count, key = { steps.row(it).step.row.id }) { at ->
                val choice = steps.row(at)
                val place = RowPlace.at(at, steps.count)
                ChoiceStepRow(choice, place, onTap = { tick(choice.step.row.id, !choice.isLinked) }, Modifier.animateItem())
            }

            if (loops.count > 0) {
                item("loops") {
                    val says = when (side) {
                        LinkedSide.Requires -> R.plurals.come_after_this
                        LinkedSide.Opens -> R.plurals.come_before_this
                    }
                    LoopsRow(counted(says, loops.count), isUnfolded, onTap = { isUnfolded = !isUnfolded })
                }
            }
            if (isUnfolded) items(loops.count, key = { "loop ${loops.row(it).row.id}" }) { LoopingRow(loops.row(it)) }
        }
    }
}

@Composable
private fun ChoiceStepRow(choice: ChoiceStep, place: RowPlace, onTap: () -> Unit, modifier: Modifier) {
    val row = choice.step.row

    ListRow(
        RowWords(stepTitle(row.title)),
        modifier.semantics {
            role = Role.Checkbox
            toggleableState = ToggleableState(choice.isLinked)
        },
        voice = RowVoice.Body,
        place = place,
        acts = RowActs(onTap),
        ground = chosenGround(choice.isLinked),
        lead = { StateSymbol(choice.step.state, row.kind.hue.colour) },
        trail = if (!choice.isLinked) null else ({
            Icon(painterResource(Design.drawable.check), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
        }),
    )
}

@Composable
private fun LoopsRow(words: String, isUnfolded: Boolean, onTap: () -> Unit) {
    val turn by animateFloatAsState(if (isUnfolded) 180f else 0f, label = "the fold's arrow")

    ListRow(
        RowPlace.Bare,
        voice = RowVoice.Quiet,
        acts = RowActs(onTap),
        trail = { Icon(painterResource(Design.drawable.keyboard_arrow_down), contentDescription = null, Modifier.rotate(turn)) },
    ) { Text(words, style = MaterialTheme.typography.bodyMedium) }
}

@Composable
private fun LoopingRow(step: PlacedStep) {
    ListRow(
        RowWords(stepTitle(step.row.title)),
        voice = RowVoice.Quiet,
        place = RowPlace.Bare,
        lead = { StateSymbol(step.state, step.row.kind.hue.colour) },
    )
}
