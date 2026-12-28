package works.windmill.roadmap.graph

import androidx.activity.compose.BackHandler
import androidx.compose.animation.rememberSplineBasedDecay
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import kotlin.math.hypot
import kotlin.math.max
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.ColumnWidth
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapDoors
import works.windmill.roadmap.OpenPages
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.GraphCanvas
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.number

// How wide a step's disc reads well, and how much wider where there is room.
private const val DISC = 32.0
private const val WIDE_DISC = 38.4
private val Wide = 600.dp

// A finger takes a step by its disc, or by this much around its middle where the disc is smaller.
private const val TAKES = 24.0

// What is done from the map itself.
internal class MapUse(val onStep: (StepRow) -> Unit, val onBoard: () -> Unit)

// A roadmap as a map, under the same bar as its Board. It lies under the whole window, and what is shown whole stands
// between the bar and the foot.
@Composable
internal fun GraphPage(
    drawn: DrawnGraph?,
    open: OpenPages,
    acts: StepActs,
    doors: RoadmapDoors,
    pages: RoadmapPages,
    bar: @Composable () -> Unit,
    onPaste: () -> Unit,
    snackbar: @Composable () -> Unit,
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
        pages.select(step.id)
        graph.place(step.id)?.let { view.show(graph.seats.across[it], graph.seats.down[it]) }
        Unit
    }

    BackHandler(enabled = chosen != null && open == pages.open) { pages.select(null) }
    LaunchedEffect(view) { view.watch { pages.leaveAt(id, it) } }
    Seek(graph, view, open.sought, acts, pages)

    Scaffold(
        topBar = { OnColumn(bar) },
        bottomBar = {
            val stage = view.stage
            val offer = remember(graph, stage, view.resting) { stage?.let { offer(graph, it, view) } }

            OnColumn {
                if (chosen != null && row != null) {
                    ChosenFoot(row, graph.state(chosen), acts)
                } else {
                    MapFoot(
                        graph,
                        offer,
                        onCoach = { acts.askCoach(null) }.takeIf { doors.onCoach != null },
                        onStep = pick,
                        onFit = view::showWhole,
                        onNew = { acts.begin() },
                        onPaste = onPaste,
                    )
                }
            }
        },
        snackbarHost = snackbar,
    ) { inside -> MapPane(graph, drawn.roadmap, view, chosen, acts, pages, inside, MapUse(pick, acts::showBoard)) }
}

// A bar as wide as the Board has it.
@Composable
private fun OnColumn(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxWidth(), Alignment.Center) { Box(Modifier.widthIn(max = ColumnWidth)) { content() } }
}

// Brings a step into the middle that was asked for on the Board, or has just been made.
@Composable
private fun Seek(graph: Graph, view: MapView, sought: String?, acts: StepActs, pages: RoadmapPages) {
    if (sought == null) return

    LaunchedEffect(graph, sought, view.stage == null) {
        val step = graph.place(sought) ?: return@LaunchedEffect
        if (view.stage == null) return@LaunchedEffect

        view.show(graph.seats.across[step], graph.seats.down[step])
        if (sought in acts.work.made) acts.work.lightMade()
        pages.found()
    }
}

@Composable
private fun MapPane(
    graph: Graph,
    roadmap: OpenRoadmap,
    view: MapView,
    chosen: Int?,
    acts: StepActs,
    pages: RoadmapPages,
    inside: PaddingValues,
    use: MapUse,
) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val sides = WindowInsets.safeDrawing
    val canvas = with(density) {
        GraphCanvas(
            width = maxWidth.value.toDouble(),
            height = maxHeight.value.toDouble(),
            left = sides.getLeft(this, direction).toDp().value.toDouble(),
            top = inside.calculateTopPadding().value.toDouble(),
            right = sides.getRight(this, direction).toDp().value.toDouble(),
            bottom = inside.calculateBottomPadding().value.toDouble(),
            disc = if (minOf(maxWidth, maxHeight) >= Wide) WIDE_DISC else DISC,
        )
    }
    val stage = remember(graph.seats, canvas) { Stage(canvas, graph.framing(canvas), graph.seats.bounds) }
    SideEffect { view.stage = stage }

    val colours = mapColours()
    val type = mapType(canvas.width)
    val openings = openings(graph)
    val sketch = remember(graph, colours, density) { MapSketch(graph, colours, density.density) }
    val mark = painterResource(Design.drawable.stacks)
    val nameSketch = remember(type, colours, openings, mark) { NameSketch(type, colours, openings, mark) }
    val names = remember(view) { MapNames() }
    val additions = remember(type, openings) { type.additions(openings) }
    val moment by rememberUpdatedState { view.camera?.let { NamesMoment(canvas, it, chosen, additions) } }
    LaunchedEffect(graph, type) { names.follow(graph, type.measured) { moment() } }

    val gestures = WindowInsets.systemGestures
    val edges = BackEdges(gestures.getLeft(density, direction), gestures.getRight(density, direction))
    val haptics = LocalHapticFeedback.current
    val tap by rememberUpdatedState { at: Offset ->
        val step = taken(graph, stage, sketch, view, at, density)
        if (step != null) haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
        pages.select(step?.let { graph.steps(listOf(it)).single().id })
    }

    val still = rememberStill()
    Box(
        Modifier
            .fillMaxSize()
            .mapGestures(view, edges, rememberSplineBasedDecay()) { tap(it) }
            .mapDrawing(view, stage, sketch, names, nameSketch, chosen, still),
    ) {
        MapReader(graph, roadmap.counts, stage, view, chosen, acts, use)
    }

    Melting(Modifier.align(Alignment.TopCenter).padding(top = inside.calculateTopPadding()), isUnderBar = true)
    Melting(Modifier.align(Alignment.BottomCenter).padding(bottom = inside.calculateBottomPadding()), isUnderBar = false)
}

// The nearest step that a finger can mean at this place.
private fun taken(graph: Graph, stage: Stage, sketch: MapSketch, view: MapView, at: Offset, density: Density): Int? {
    val camera = view.camera ?: return null
    val across = with(density) { at.x.toDp().value }
    val down = with(density) { at.y.toDp().value }
    var nearest: Int? = null
    var least = Double.MAX_VALUE

    for (step in 0 until graph.seats.count) {
        val far = hypot(
            stage.across(camera, graph.seats.across[step].toDouble()) - across,
            stage.down(camera, graph.seats.down[step].toDouble()) - down,
        )
        if (far < least && far <= max(TAKES, sketch.disc(step, camera.zoom) / 2.0)) {
            nearest = step
            least = far
        }
    }

    return nearest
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
    OpenedState.Readable -> opened.counts?.let { stringResource(R.string.of_total, number(it.done), number(it.total)) }.orEmpty()
    OpenedState.LoopsBack -> stringResource(R.string.loops_back)
    OpenedState.Missing -> stringResource(R.string.not_found)
    OpenedState.Unread -> stringResource(R.string.not_loaded)
}

@Composable
private fun NotSeated(inside: PaddingValues, onBoard: () -> Unit) = Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
    StatePage(StateSymbol.Unread, stringResource(R.string.roadmap_not_loaded)) {
        Button(stringResource(R.string.show_board), onBoard)
    }
}
