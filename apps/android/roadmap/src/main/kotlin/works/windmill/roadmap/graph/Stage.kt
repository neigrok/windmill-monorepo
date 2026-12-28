package works.windmill.roadmap.graph

import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.ln
import kotlin.math.min
import works.windmill.roadmap.kept.Bounds
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Framing
import works.windmill.roadmap.kept.GraphCanvas

// Below this difference in zoom a glide has no one point to grow around, and goes straight.
private const val SAME_ZOOM = 1e-3

// A roadmap on a canvas: where a point of its world is seen, and how far a finger may take it. Places on it are in dp.
internal class Stage(val canvas: GraphCanvas, val framing: Framing, private val bounds: Bounds) {
    fun across(camera: Camera, x: Double) = (x - camera.across) * camera.zoom + canvas.middleAcross

    fun down(camera: Camera, y: Double) = (y - camera.down) * camera.zoom + canvas.middleDown

    fun isFree(across: Double, down: Double) =
        across in canvas.left..canvas.width - canvas.right && down in canvas.top..canvas.height - canvas.bottom

    // The nearest camera that still has the roadmap before it.
    fun held(camera: Camera) = Camera(
        camera.across.coerceIn(bounds.left, bounds.right),
        camera.down.coerceIn(bounds.top, bounds.bottom),
        camera.zoom.coerceIn(framing.floor, framing.ceiling),
    )

    fun moved(camera: Camera, across: Double, down: Double) =
        held(camera.copy(across = camera.across - across / camera.zoom, down = camera.down - down / camera.zoom))

    // What is under this place stays under it.
    fun zoomed(camera: Camera, by: Double, across: Double, down: Double): Camera {
        val zoom = (camera.zoom * by).coerceIn(framing.floor, framing.ceiling)
        val aside = across - canvas.middleAcross
        val below = down - canvas.middleDown

        return held(
            Camera(
                camera.across + aside / camera.zoom - aside / zoom,
                camera.down + below / camera.zoom - below / zoom,
                zoom,
            ),
        )
    }

    // How long a glide takes: a short way less, and one across the whole canvas more.
    fun lasts(from: Camera, to: Camera): Int {
        val side = min(canvas.width - canvas.left - canvas.right, canvas.height - canvas.top - canvas.bottom)
        val zoom = min(from.zoom, to.zoom)
        val way = hypot(to.across - from.across, to.down - from.down) * zoom

        return when {
            way <= side / 2 -> 480
            way < side -> 600
            else -> 720
        }
    }
}

// The way from one camera to another, of which `at` tells any part from 0 to 1. The map grows evenly, around one point that stands still.
internal class Glide(private val from: Camera, private val to: Camera) {
    fun at(part: Double): Camera {
        if (part >= 1) return to

        val growth = ln(to.zoom / from.zoom)
        if (growth in -SAME_ZOOM..SAME_ZOOM) {
            return Camera(
                from.across + (to.across - from.across) * part,
                from.down + (to.down - from.down) * part,
                from.zoom + (to.zoom - from.zoom) * part,
            )
        }

        val zoom = from.zoom * exp(growth * part)
        val stillAcross = (to.across * to.zoom - from.across * from.zoom) / (to.zoom - from.zoom)
        val stillDown = (to.down * to.zoom - from.down * from.zoom) / (to.zoom - from.zoom)
        return Camera(
            stillAcross + (from.across - stillAcross) * from.zoom / zoom,
            stillDown + (from.down - stillDown) * from.zoom / zoom,
            zoom,
        )
    }
}
