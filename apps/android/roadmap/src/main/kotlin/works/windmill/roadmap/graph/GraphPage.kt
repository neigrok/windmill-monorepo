package works.windmill.roadmap.graph

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlin.math.max
import works.windmill.design.acts.Button
import works.windmill.design.acts.rememberTouch
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.words.number
import works.windmill.roadmap.OpenPages
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.landed.LandedFoot
import works.windmill.roadmap.landed.Telling

// What is done from the map itself.
internal class MapUse(val onStep: (StepRow) -> Unit, val onSelect: (String?) -> Unit, val onBoard: () -> Unit)

// A roadmap as a map, under the same bar as its Board. It lies under the whole window, and what is shown whole stands
// between the bar and the foot.
@Composable
internal fun GraphPage(
    drawn: DrawnGraph?,
    open: OpenPages,
    acts: StepActs,
    pages: RoadmapPages,
    bar: @Composable () -> Unit,
    plus: @Composable () -> Unit,
    snackbar: @Composable () -> Unit,
    telling: Telling? = null,
    onSelect: (String?) -> Unit = pages::select,
) {
    val graph = drawn?.graph
    if (graph == null) {
        RoomPage(bar) { inside ->
            if (drawn == null) LoadingPage(Modifier.padding(inside)) else NotSeated(inside, onBoard = acts::showBoard)
        }
        return
    }

    val scope = rememberCoroutineScope()
    val id = drawn.roadmap.id
    val view = remember(id) { MapView(open.cameras[id], scope) }
    val chosen = remember(graph, open.selected) { open.selected?.let(graph::place) }
    val row = remember(graph, chosen) { chosen?.let { graph.steps(listOf(it)).single() } }
    val pick = { step: StepRow ->
        onSelect(step.id)
        graph.place(step.id)?.let { view.show(graph.seats.across[it], graph.seats.down[it]) }
        Unit
    }

    BackHandler(enabled = chosen != null && open == pages.open) { onSelect(null) }
    LaunchedEffect(view) { view.watch { pages.leaveAt(id, it) } }
    Seek(graph, view, open.sought, acts)

    Scaffold(
        topBar = { OnColumn(bar) },
        bottomBar = {
            val stage = view.stage
            val offer = remember(graph, stage, view.resting) { stage?.let { offer(graph, it, view) } }

            OnColumn {
                when {
                    telling != null -> LandedFoot(telling, acts.door)
                    chosen != null && row != null -> ChosenFoot(row, graph.state(chosen), acts)
                    else -> MapFoot(
                        graph,
                        offer,
                        acts.door,
                        onStep = pick,
                        onFit = view::showWhole,
                        plus,
                    )
                }
            }
        },
        snackbarHost = snackbar,
    ) { inside -> MapPane(graph, drawn.roadmap, view, chosen, acts, inside, MapUse(pick, onSelect, acts::showBoard)) }
}

// A bar as wide as the Board has it.
@Composable
private fun OnColumn(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxWidth(), Alignment.Center) { Box(Modifier.widthIn(max = ColumnWidth)) { content() } }
}

// Brings a step into the middle that was asked for on the Board, or has just been made.
@Composable
private fun Seek(graph: Graph, view: MapView, sought: String?, acts: StepActs) {
    if (sought == null) return

    LaunchedEffect(graph, sought, view.stage == null) {
        val step = graph.place(sought) ?: return@LaunchedEffect
        if (view.stage == null) return@LaunchedEffect

        view.show(graph.seats.across[step], graph.seats.down[step])
        acts.found(sought)
    }
}

@Composable
private fun MapPane(
    graph: Graph,
    roadmap: OpenRoadmap,
    view: MapView,
    chosen: Int?,
    acts: StepActs,
    inside: PaddingValues,
    use: MapUse,
) = Box(Modifier.fillMaxSize()) {
    val direction = LocalLayoutDirection.current
    val sides = WindowInsets.safeDrawing.asPaddingValues()
    val covered = PaddingValues(
        start = sides.calculateStartPadding(direction),
        top = inside.calculateTopPadding(),
        end = sides.calculateEndPadding(direction),
        bottom = inside.calculateBottomPadding(),
    )
    val touch = rememberTouch()

    MapGround(
        graph,
        view,
        covered,
        openings = openings(graph),
        chosen = chosen,
        onTap = { step ->
            if (step != null) touch.step()
            use.onSelect(step?.let { graph.steps(listOf(it)).single().id })
        },
    ) { stage -> MapReader(graph, roadmap.counts, stage, view, chosen, acts, use) }

    Melting(Modifier.align(Alignment.TopCenter).padding(top = covered.calculateTopPadding()), isUnderBar = true)
    Melting(Modifier.align(Alignment.BottomCenter).padding(bottom = covered.calculateBottomPadding()), isUnderBar = false)
}

// The map melts into the page as it nears the bar and the foot, as a list does.
@Composable
private fun Melting(modifier: Modifier, isUnderBar: Boolean) {
    val page = MaterialTheme.colorScheme.surface
    val ground = listOf(page, page.copy(alpha = 0f))

    Box(
        modifier
            .widthIn(max = ColumnWidth)
            .fillMaxWidth()
            .height(24.dp)
            .background(Brush.verticalGradient(if (isUnderBar) ground else ground.reversed())),
    )
}

@Composable
private fun openings(graph: Graph): List<Opening> {
    val rows = remember(graph) { graph.openings.zip(graph.steps(graph.openings)) }

    return rows.map { (step, row) -> Opening(step, row.opens?.let { openedWords(it) }.orEmpty()) }
}

// The step's name is that of the roadmap already, so only what is left to say stands under it.
@Composable
private fun openedWords(opened: OpenedRoadmap): String = when (opened.state) {
    OpenedState.Readable -> {
        val counts = opened.counts
        when {
            counts == null -> ""
            counts.total == 0 -> stringResource(R.string.no_steps)
            else -> stringResource(R.string.of_total, number(counts.done), number(counts.total))
        }
    }
    OpenedState.LoopsBack -> stringResource(R.string.loops_back)
    OpenedState.Missing -> stringResource(R.string.not_found)
    OpenedState.OnItsWay -> ""
}

@Composable
private fun NotSeated(inside: PaddingValues, onBoard: () -> Unit) = Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
    StatePage(StateSymbol.Unread, stringResource(R.string.roadmap_not_loaded)) {
        Button(stringResource(R.string.show_board), onBoard)
    }
}
