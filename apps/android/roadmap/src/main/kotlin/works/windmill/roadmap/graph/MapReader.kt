package works.windmill.roadmap.graph

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.ScrollAxisRange
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.scrollBy
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.semantics.verticalScrollAxisRange
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import works.windmill.roadmap.R
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.board.openedLine
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kindName
import works.windmill.roadmap.progress
import works.windmill.roadmap.stepTitle

// How many steps TalkBack has before it at once.
private const val WINDOW = 50

// How large a step is under a finger that explores.
private val Target = 48.dp

// The map for whoever hears it. A canvas says nothing by itself, so each step has a place of its own over it, in the order
// of a walk along the branches. A long roadmap goes by a window at a time, as a list does when it scrolls.
@Composable
internal fun MapReader(graph: Graph, counts: Counts, stage: Stage, view: MapView, chosen: Int?, acts: StepActs, use: MapUse) {
    val walk = graph.seats.walk
    val last = (walk.size - 1) / WINDOW
    var window by rememberSaveable { mutableIntStateOf(0) }
    val seen = window.coerceAtMost(last)
    val says = "${stringResource(R.string.graph)}, ${progress(counts)}. ${stringResource(R.string.board_lists_every_step)}"
    val showBoard = stringResource(R.string.show_board)

    LaunchedEffect(graph.seats, chosen) { if (chosen != null) window = walk.indexOf(chosen) / WINDOW }

    Box(
        Modifier.fillMaxSize().semantics {
            contentDescription = says
            isTraversalGroup = true
            collectionInfo = CollectionInfo(rowCount = walk.size, columnCount = 1)
            customActions = listOf(CustomAccessibilityAction(showBoard) { use.onBoard(); true })
            verticalScrollAxisRange = ScrollAxisRange({ seen.toFloat() }, { last.toFloat() })
            scrollBy { _, down ->
                val next = (if (down > 0) seen + 1 else seen - 1).coerceIn(0, last)
                window = next
                next != seen
            }
        },
    ) {
        val places = remember(graph, seen) { walk.asList().drop(seen * WINDOW).take(WINDOW) }
        val rows = remember(graph, places) { graph.steps(places) }

        rows.forEachIndexed { at, row ->
            key(row.id) { ReadStep(row, graph, places[at], at, stage, view, isChosen = places[at] == chosen, acts, use) }
        }
    }
}

// A step that is out of sight stands at the edge that it lies behind.
@Composable
private fun ReadStep(
    row: StepRow,
    graph: Graph,
    step: Int,
    at: Int,
    stage: Stage,
    view: MapView,
    isChosen: Boolean,
    acts: StepActs,
    use: MapUse,
) {
    val state = graph.state(step)
    val said = saidOf(row, state)
    val menu = acts.menu(row, state)
    val takesBack = stringResource(R.string.done_and_reset)

    Box(
        Modifier
            .offset {
                val camera = view.resting ?: stage.framing.whole
                val canvas = stage.canvas
                val half = Target.value / 2.0
                val across = stage.across(camera, graph.seats.across[step].toDouble())
                val down = stage.down(camera, graph.seats.down[step].toDouble())

                // Where the map has less room than one step, the left and the upper edge count.
                val inWidth = across.coerceAtMost(canvas.width - canvas.right - half).coerceAtLeast(canvas.left + half)
                val inHeight = down.coerceAtMost(canvas.height - canvas.bottom - half).coerceAtLeast(canvas.top + half)

                IntOffset((inWidth - half).dp.roundToPx(), (inHeight - half).dp.roundToPx())
            }
            .size(Target)
            .semantics {
                contentDescription = said
                role = Role.Button
                selected = isChosen
                if (acts.mark(row.id) == true) stateDescription = takesBack
                traversalIndex = at.toFloat()
                customActions = menu.all.map { CustomAccessibilityAction(it.words) { it.act(); true } }
                onClick {
                    use.onStep(row)
                    true
                }
            },
    )
}

// "Read the wind, Up next, Sky", and how far the roadmap is that it opens.
@Composable
internal fun saidOf(row: StepRow, state: StepState): String {
    val stands = when (state) {
        StepState.UpNext -> R.string.up_next
        StepState.Locked -> R.string.locked
        StepState.Done -> R.string.steps_done
    }

    return listOfNotNull(stepTitle(row.title), stringResource(stands), kindName(row.kind), row.opens?.let { openedLine(it) })
        .filter { it.isNotEmpty() }
        .joinToString()
}
