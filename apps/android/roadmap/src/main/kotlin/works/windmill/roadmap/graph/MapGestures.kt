package works.windmill.roadmap.graph

import androidx.compose.animation.core.DecayAnimationSpec
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlin.math.pow

// How far a finger goes, after a double tap that it has not left, for the map to grow twofold.
private val DOUBLES_IN = 120.dp

// How near two taps are to be one double tap.
private val SAME_PLACE = 48.dp

// The side edges of a window, in px, where the system's gesture of Back begins.
internal class BackEdges(val left: Int, val right: Int)

private enum class Doing { Nothing, Moving, Pinching, Zooming, LeftToBack }

// One finger moves the map and two pinch it. A double tap brings it nearer, and one that is held zooms as the finger goes
// down or up. A tap is told at once, since nothing it does stands in the way of a second.
internal fun Modifier.mapGestures(
    view: MapView,
    edges: BackEdges,
    slowing: DecayAnimationSpec<Float>,
    onTap: (Offset) -> Unit,
): Modifier = pointerInput(view, edges.left, edges.right, slowing) {
    var tappedAt = 0L
    var tapped = Offset.Unspecified

    awaitEachGesture {
        val down = awaitFirstDown()
        val wasGliding = view.touch()
        val isFirst = tapped == Offset.Unspecified ||
            down.uptimeMillis - tappedAt > viewConfiguration.doubleTapTimeoutMillis ||
            (down.position - tapped).getDistance() > SAME_PLACE.toPx()
        val isAtEdge = down.position.x < edges.left || down.position.x > size.width - edges.right
        val hand = Hand(down, view, isFirst, isAtEdge, this, viewConfiguration.touchSlop)

        try {
            while (hand.follows(awaitPointerEvent())) Unit
        } finally {
            view.letGo()
        }

        val isTap = hand.doing == Doing.Nothing && hand.hasLeft
        when {
            isTap && !isFirst -> view.stepIn(down.position.x.toDp().value.toDouble(), down.position.y.toDp().value.toDouble())
            isTap && !wasGliding -> onTap(down.position)
            hand.doing == Doing.Moving && hand.hasLeft -> {
                val speed = hand.speed()
                view.fling(speed.x.toDp().value, speed.y.toDp().value, slowing)
            }
        }

        tapped = if (isTap && isFirst) down.position else Offset.Unspecified
        tappedAt = down.uptimeMillis
    }
}

// One gesture, from the first finger down to the last one up.
private class Hand(
    private val down: PointerInputChange,
    private val view: MapView,
    private val isFirst: Boolean,
    private val isAtEdge: Boolean,
    density: Density,
    private val slop: Float,
) : Density by density {
    var doing = Doing.Nothing
        private set

    // Every finger went up, and nobody else took the gesture.
    var hasLeft = false
        private set

    private val tracker = VelocityTracker().apply { addPointerInputChange(down) }
    private var gone = Offset.Zero

    // Whether the gesture goes on.
    fun follows(event: PointerEvent): Boolean {
        if (event.changes.any { it.isConsumed }) return false

        val fingers = event.changes.filter { it.pressed }
        hasLeft = fingers.isEmpty()
        if (hasLeft) return false

        if (fingers.size > 1) pinch(event) else goOn(fingers.single())
        event.changes.forEach { it.consume() }
        return true
    }

    private fun pinch(event: PointerEvent) {
        doing = Doing.Pinching
        val pan = event.calculatePan()
        val middle = event.calculateCentroid()

        view.move(dp(pan.x), dp(pan.y))
        if (middle.isSpecified) view.zoom(event.calculateZoom().toDouble(), dp(middle.x), dp(middle.y))
    }

    private fun goOn(finger: PointerInputChange) {
        val way = finger.positionChange()
        tracker.addPointerInputChange(finger)
        gone += way

        if (doing == Doing.Nothing && gone.getDistance() > slop) {
            doing = when {
                !isFirst -> Doing.Zooming
                isAtEdge -> Doing.LeftToBack
                else -> Doing.Moving
            }
            return
        }

        when (doing) {
            Doing.Nothing, Doing.LeftToBack -> Unit
            // A finger that is left of a pinch goes on moving the map, and flings nothing.
            Doing.Moving, Doing.Pinching -> view.move(dp(way.x), dp(way.y))
            Doing.Zooming -> view.zoom(2.0.pow((way.y / DOUBLES_IN.toPx()).toDouble()), dp(down.position.x), dp(down.position.y))
        }
    }

    fun speed(): Velocity = tracker.calculateVelocity()

    private fun dp(px: Float) = px.toDp().value.toDouble()
}
