package works.windmill.roadmap.graph

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.CompositingStrategy
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.unit.IntSize
import kotlin.math.abs
import kotlin.math.roundToInt
import works.windmill.roadmap.kept.Camera

// With more steps in view than this, a map that moves is a picture of itself that moves.
private const val CROWD = 250

// How much around the canvas such a picture holds, as a part of its size on every side, and how much it may be stretched.
private const val BEYOND = 0.25f
private const val STRETCH = 1.5

// Draws the map where the camera is. Whatever moves is read here and nowhere earlier, so that a finger that moves the map
// has it drawn and nothing composed or measured.
internal fun Modifier.mapDrawing(
    view: MapView,
    stage: Stage,
    sketch: MapSketch,
    names: MapNames,
    nameSketch: NameSketch,
    chosen: Int?,
    still: Still,
): Modifier = drawBehind {
    val camera = view.camera ?: return@drawBehind

    if (view.isMoving && sketch.stepsInView(stage, camera) > CROWD) {
        still.draw(this, stage, sketch, camera, chosen)
    } else {
        still.forget()
        drawIntoCanvas { sketch.draw(it.nativeCanvas, stage, camera, chosen) }
    }
    names.riding?.let { nameSketch.draw(this, it, sketch, stage, camera) }
}

// A crowd of steps as a picture, which the phone moves and stretches by itself. It is taken anew once it is stretched too
// far or an edge of it would come into view.
internal class Still(private val layer: GraphicsLayer) {
    private var taken: Taken? = null

    private class Taken(val sketch: MapSketch, val stage: Stage, val chosen: Int?, val camera: Camera)

    fun forget() {
        taken = null
    }

    fun draw(scope: DrawScope, stage: Stage, sketch: MapSketch, camera: Camera, chosen: Int?) = with(scope) {
        val last = taken?.takeIf { it.sketch === sketch && it.stage === stage && it.chosen == chosen && it.reaches(camera) }
        val from = last ?: Taken(sketch, stage, chosen, camera).also { take(it) }

        val grown = (camera.zoom / from.camera.zoom).toFloat()
        val margin = Offset(size.width * BEYOND, size.height * BEYOND)
        val middle = Offset((stage.canvas.middleAcross * density).toFloat(), (stage.canvas.middleDown * density).toFloat())

        // The layer grows around the point that was in the middle when it was taken.
        layer.pivotOffset = margin + middle
        layer.scaleX = grown
        layer.scaleY = grown
        layer.translationX = ((from.camera.across - camera.across) * camera.zoom * density).toFloat() - margin.x
        layer.translationY = ((from.camera.down - camera.down) * camera.zoom * density).toFloat() - margin.y
        drawLayer(layer)
    }

    private fun DrawScope.take(anew: Taken) {
        val whole = 1 + BEYOND * 2
        val aside = size.width * BEYOND
        val above = size.height * BEYOND

        // While it is recorded the scope has the layer's size.
        layer.compositingStrategy = CompositingStrategy.Offscreen
        layer.record(size = IntSize((size.width * whole).roundToInt(), (size.height * whole).roundToInt())) {
            translate(aside, above) {
                drawIntoCanvas { anew.sketch.draw(it.nativeCanvas, anew.stage, anew.camera, anew.chosen, BEYOND) }
            }
        }
        taken = anew
    }

    private fun Taken.reaches(now: Camera): Boolean {
        val grown = now.zoom / camera.zoom
        if (grown > STRETCH || grown < 1 / STRETCH) return false

        val canvas = stage.canvas
        val aside = abs(now.across - camera.across) * now.zoom
        val below = abs(now.down - camera.down) * now.zoom

        return aside <= spare(canvas.middleAcross, canvas.width, grown) && below <= spare(canvas.middleDown, canvas.height, grown)
    }
}

// How far a picture that has grown may be moved along one side of the canvas before its edge comes into view.
private fun spare(middle: Double, side: Double, grown: Double) =
    minOf((middle + side * BEYOND) * grown - middle, (side - middle + side * BEYOND) * grown - (side - middle))

@Composable
internal fun rememberStill(): Still {
    val layer = rememberGraphicsLayer()
    return remember(layer) { Still(layer) }
}
