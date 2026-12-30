package works.windmill.roadmap.graph

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.DecayAnimationSpec
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlin.math.hypot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import works.windmill.roadmap.kept.Camera

// How much nearer a double tap brings the map, and how long that takes.
private const val STEP_IN = 2.0
private const val STEP_IN_LASTS = 300
private val Settling = CubicBezierEasing(0.16f, 1f, 0.3f, 1f)

// Where a person has taken the map. It lives on the main thread, and is read as a frame is drawn, so that a finger that moves
// the map composes nothing.
@Stable
internal class MapView(kept: Camera?, private val scope: CoroutineScope) {
    var stage by mutableStateOf<Stage?>(null)

    // None while the whole roadmap is shown, which then stays whole when it grows or the window turns.
    var chosen by mutableStateOf(kept)
        private set

    private var isTouched by mutableStateOf(false)
    private var isGliding by mutableStateOf(false)
    private var motion: Job? = null

    val isMoving get() = isTouched || isGliding

    val camera: Camera? get() = stage?.run { chosen?.let(::held) ?: framing.whole }

    // Where the map stood still last. What is told of it, and what is offered for it, waits for that.
    var resting by mutableStateOf<Camera?>(null)
        private set

    suspend fun watch(onRest: (chosen: Camera?) -> Unit) = snapshotFlow { camera.takeUnless { isMoving } }.filterNotNull().collect {
        resting = it
        onRest(chosen)
    }

    // A finger holds the map, which stands still under it. Answers whether it was on its way somewhere.
    fun touch(): Boolean {
        val wasGliding = isGliding
        stop()
        isTouched = true

        return wasGliding
    }

    fun letGo() {
        isTouched = false
    }

    private fun stop() {
        motion?.cancel()
        isGliding = false
    }

    fun move(across: Double, down: Double) = change { moved(it, across, down) }

    fun zoom(by: Double, across: Double, down: Double) = change { zoomed(it, by, across, down) }

    private fun change(to: Stage.(Camera) -> Camera) {
        val from = camera ?: return
        chosen = stage?.to(from)
    }

    // On by itself with the speed of the finger, in dp a second, until it runs out or meets the roadmap's edge.
    fun fling(across: Float, down: Float, slowing: DecayAnimationSpec<Float>) {
        val speed = hypot(across, down)
        if (speed == 0f) return

        glide {
            var gone = 0f
            AnimationState(0f, speed).animateDecay(slowing) {
                val before = camera
                move((value - gone).toDouble() * across / speed, (value - gone).toDouble() * down / speed)
                if (value != gone && camera == before) cancelAnimation()
                gone = value
            }
        }
    }

    fun stepIn(across: Double, down: Double) {
        val from = camera ?: return
        val to = stage?.zoomed(from, STEP_IN, across, down) ?: return
        glide { follow(Glide(from, to), STEP_IN_LASTS) }
    }

    fun showWhole() {
        val from = camera ?: return
        val stage = stage ?: return
        val whole = stage.framing.whole

        glide {
            follow(Glide(from, whole), stage.lasts(from, whole))
            chosen = null
        }
    }

    // Brings a point of the world into the middle, as near as a step reads well.
    fun show(across: Float, down: Float) {
        val from = camera ?: return
        val stage = stage ?: return
        val near = maxOf(from.zoom, stage.framing.readable)
        val to = stage.held(Camera(across.toDouble(), down.toDouble(), near))

        glide { follow(Glide(from, to), stage.lasts(from, to)) }
    }

    // With the phone's animations off it is there at once.
    private suspend fun follow(glide: Glide, lasts: Int) =
        animate(0f, 1f, animationSpec = tween(lasts, easing = Settling)) { part, _ -> chosen = glide.at(part.toDouble()) }

    private fun glide(way: suspend () -> Unit) {
        stop()
        isGliding = true
        motion = scope.launch {
            way()
            isGliding = false
        }
    }
}
