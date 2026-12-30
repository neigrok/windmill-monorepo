package works.windmill.roadmap.graph

import androidx.compose.animation.rememberSplineBasedDecay
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import kotlin.math.hypot
import kotlin.math.max
import works.windmill.design.R as Design
import works.windmill.roadmap.kept.GraphCanvas
import works.windmill.roadmap.kept.MapPicture
import works.windmill.roadmap.kept.Marks
import works.windmill.roadmap.kept.NamesMoment

// How wide a step's disc reads well, and how much wider where there is room.
private const val DISC = 32.0
private const val WIDE_DISC = 38.4
private val Wide = 600.dp

// A finger takes a step by its disc, or by this much around its middle where the disc is smaller.
private const val TAKES = 24.0

// A map that fingers move, with its names, as large as its place. What is shown whole stands in what is not `covered` of it.
@Composable
internal fun MapGround(
    map: MapPicture,
    view: MapView,
    covered: PaddingValues,
    openings: List<Opening> = emptyList(),
    chosen: Int? = null,
    marks: Marks? = null,
    onTap: (step: Int?) -> Unit = {},
    over: @Composable (Stage) -> Unit = {},
) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val canvas = GraphCanvas(
        width = maxWidth.value.toDouble(),
        height = maxHeight.value.toDouble(),
        left = covered.calculateLeftPadding(direction).value.toDouble(),
        top = covered.calculateTopPadding().value.toDouble(),
        right = covered.calculateRightPadding(direction).value.toDouble(),
        bottom = covered.calculateBottomPadding().value.toDouble(),
        disc = if (minOf(maxWidth, maxHeight) >= Wide) WIDE_DISC else DISC,
    )
    val stage = remember(map.seats, canvas) { Stage(canvas, map.framing(canvas), map.seats.bounds) }
    SideEffect { view.stage = stage }

    val colours = mapColours()
    val symbols = rememberMarkSymbols()
    val sketch = remember(map, marks, colours, density, symbols) {
        MapSketch(map, colours, density.density, marks?.let { MarkSketch(map.seats, it, colours, symbols, density.density) })
    }

    val type = mapType(canvas.width)
    val stacks = painterResource(Design.drawable.stacks)
    val nameSketch = remember(type, colours, openings, stacks, marks) { NameSketch(type, colours, openings, stacks, marks) }
    val names = remember(view) { MapNames() }
    val additions = remember(type, openings) { type.additions(openings) }
    // The name of a step that is new or chosen comes before all others.
    val moment by rememberUpdatedState { view.camera?.let { NamesMoment(canvas, it, chosen ?: marks?.newStep, additions) } }
    LaunchedEffect(map, type) { names.follow(map, type.measured) { moment() } }

    val gestures = WindowInsets.systemGestures
    val edges = BackEdges(gestures.getLeft(density, direction), gestures.getRight(density, direction))
    val tap by rememberUpdatedState { at: Offset -> onTap(taken(map, stage, sketch, view, at, density)) }

    val still = rememberStill()
    Box(
        Modifier
            .fillMaxSize()
            .mapGestures(view, edges, rememberSplineBasedDecay()) { tap(it) }
            .mapDrawing(view, stage, sketch, names, nameSketch, chosen, still),
    ) { over(stage) }
}

// The nearest step that a finger can mean at this place.
private fun taken(map: MapPicture, stage: Stage, sketch: MapSketch, view: MapView, at: Offset, density: Density): Int? {
    val camera = view.camera ?: return null
    val across = with(density) { at.x.toDp().value }
    val down = with(density) { at.y.toDp().value }
    var nearest: Int? = null
    var least = Double.MAX_VALUE

    for (step in 0 until map.seats.count) {
        val far = hypot(
            stage.across(camera, map.seats.across[step].toDouble()) - across,
            stage.down(camera, map.seats.down[step].toDouble()) - down,
        )
        if (far < least && far <= max(TAKES, sketch.disc(step, camera.zoom) / 2.0)) {
            nearest = step
            least = far
        }
    }

    return nearest
}
