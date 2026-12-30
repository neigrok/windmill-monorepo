package works.windmill.roadmap.graph

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.sqrt
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.MapPicture
import works.windmill.roadmap.kept.StepState

// Figma draws a step 32 dp wide, and these are parts of that.
private const val RING_AROUND = 44f / 32
private const val RING = 2f / 32
private const val CHOSEN_RING = 3f / 32
private const val LOCKED_RING = 1.5f / 32
private const val DOT = 10f / 32
private const val CROWNED_DOT = 9f / 32
private const val LOCKED_DOT = 9f / 32

// In dp. A line grows with the map, and is never thinner than these.
private const val LINK = 1.5f
private const val LIT_LINK = 2f
private const val THINNEST_LINK = 1f
private const val THINNEST_LIT_LINK = 1.5f
private const val THINNEST_RING = 1.25f
private const val THINNEST_CHOSEN_RING = 2f

// What is left between a disc and its ring, at least.
private const val RING_APART = 3f

// The least a disc is wide, in dp, for the dot in it to be drawn: of a locked step, and of the others.
private const val LOCKED_DOT_FROM = 18f
private const val DOT_FROM = 8f

// Past this many links in view each is drawn as straight runs, which a phone draws all at once and not one after another.
private const val DRAWN_AS_CURVES = 500
private const val MOST_RUNS = 8
private const val RUNS = 1_024

// Steps that are drawn alike, which one call draws.
private class Alike(val state: StepState, val hue: Hue, val isCrowned: Boolean, val steps: IntArray)

// Sorted by counting, since a tick has it made anew.
private fun alike(map: MapPicture, drawn: IntArray): List<Alike> {
    val crowned = map.seats.crowned
    val looks = IntArray(drawn.size) { at ->
        val step = drawn[at]
        (map.state(step).ordinal * Hue.entries.size + map.hue(step).ordinal) * 2 + if (crowned[step]) 1 else 0
    }
    val counts = IntArray(StepState.entries.size * Hue.entries.size * 2)
    for (look in looks) counts[look]++

    val steps = Array(counts.size) { IntArray(counts[it]) }
    val filled = IntArray(counts.size)
    for (at in looks.indices) steps[looks[at]][filled[looks[at]]++] = drawn[at]

    return steps.indices.filter { counts[it] > 0 }.map { look ->
        Alike(StepState.entries[look / 2 / Hue.entries.size], Hue.entries[look / 2 % Hue.entries.size], look % 2 == 1, steps[look])
    }
}

// Draws the steps and the links of one moment of a roadmap. All it needs for that it makes once: a frame allocates nothing,
// and skips what is not in view. What a proposal brings has a look of its own, which `marks` draws.
internal class MapSketch(
    map: MapPicture,
    private val colours: MapColours,
    private val density: Float,
    private val marks: MarkSketch? = null,
) {
    private val seats = map.seats

    private val alike = alike(map, (0 until seats.count).filter { marks?.drawsStep(it) != true }.toIntArray())
    private val links = seats.from.indices.filter { marks?.drawsLink(it) != true }.toIntArray()
    private val isLit = BooleanArray(seats.from.size) { map.state(seats.from[it]) == StepState.Done }

    private val points = FloatArray(seats.count * 2)
    private val runs = FloatArray(RUNS * 4)
    private val path = Path()
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
    }

    // How wide a step's disc is on the canvas, in dp.
    fun disc(step: Int, zoom: Double) = disc(seats.crowned[step], zoom)

    private fun disc(isCrowned: Boolean, zoom: Double): Float {
        val disc = seats.disc
        return if (isCrowned) max(disc.crownedWidth * zoom.toFloat(), disc.crownedLeast) else max(disc.width * zoom.toFloat(), disc.least)
    }

    // `beyond` is how much of what lies around the canvas is drawn with it, as a part of its size on every side.
    fun draw(canvas: Canvas, stage: Stage, camera: Camera, chosen: Int?, beyond: Float = 0f) {
        val sight = Sight(stage, camera, density, beyond)

        drawLinks(canvas, sight)
        marks?.drawLinks(canvas, sight, scale(sight))
        for (group in alike) drawSteps(canvas, sight, group, chosen)
        marks?.drawSteps(canvas, sight) { step -> disc(step, sight.zoom.toDouble() / density) * density }
        if (chosen != null) drawChosen(canvas, sight, chosen)
    }

    fun stepsInView(stage: Stage, camera: Camera): Int {
        val sight = Sight(stage, camera, density, beyond = 0f)
        var count = 0
        for (step in 0 until seats.count) if (sight.shows(seats.across[step], seats.down[step], around = 0f)) count++

        return count
    }

    private fun drawLinks(canvas: Canvas, sight: Sight) {
        var inView = 0
        for (link in links) if (sight.meets(seats.boxes, link * 4)) inView++

        // The lit ones lie over the others.
        val scale = scale(sight)
        for (lit in BOTH) {
            val thinnest = if (lit) THINNEST_LIT_LINK else THINNEST_LINK
            stroke.color = (if (lit) colours.litLink else colours.link).toArgb()
            stroke.strokeWidth = max((if (lit) LIT_LINK else LINK) * scale, thinnest * density)

            if (inView <= DRAWN_AS_CURVES) drawCurves(canvas, sight, lit) else drawRuns(canvas, sight, lit)
        }
    }

    // How much larger than Figma draws it the map is drawn, in px.
    private fun scale(sight: Sight) = sight.zoom * seats.disc.width / READABLE

    private fun drawCurves(canvas: Canvas, sight: Sight, lit: Boolean) {
        path.rewind()
        for (link in links) {
            if (isLit[link] != lit || !sight.meets(seats.boxes, link * 4)) continue

            val from = seats.from[link]
            val to = seats.to[link]
            path.moveTo(sight.across(seats.across[from]), sight.down(seats.down[from]))
            path.quadTo(
                sight.across(seats.bendAcross[link]),
                sight.down(seats.bendDown[link]),
                sight.across(seats.across[to]),
                sight.down(seats.down[to]),
            )
        }
        canvas.drawPath(path, stroke)
    }

    private fun drawRuns(canvas: Canvas, sight: Sight, lit: Boolean) {
        var filled = 0
        for (link in links) {
            if (isLit[link] != lit || !sight.meets(seats.boxes, link * 4)) continue

            val fromAcross = sight.across(seats.across[seats.from[link]])
            val fromDown = sight.down(seats.down[seats.from[link]])
            val toAcross = sight.across(seats.across[seats.to[link]])
            val toDown = sight.down(seats.down[seats.to[link]])
            val bendAcross = sight.across(seats.bendAcross[link])
            val bendDown = sight.down(seats.bendDown[link])

            // A curve leaves its chord by half as far as the point it bends towards, and each run by the square of their number less.
            val bow = hypot(bendAcross - (fromAcross + toAcross) / 2, bendDown - (fromDown + toDown) / 2) / 2
            val count = ceil(sqrt(bow * 2)).toInt().coerceIn(1, MOST_RUNS)
            if (filled + count > RUNS) {
                canvas.drawLines(runs, 0, filled * 4, stroke)
                filled = 0
            }

            var lastAcross = fromAcross
            var lastDown = fromDown
            for (run in 1..count) {
                val part = run.toFloat() / count
                val left = 1 - part
                val across = left * left * fromAcross + 2 * left * part * bendAcross + part * part * toAcross
                val down = left * left * fromDown + 2 * left * part * bendDown + part * part * toDown
                runs[filled * 4] = lastAcross
                runs[filled * 4 + 1] = lastDown
                runs[filled * 4 + 2] = across
                runs[filled * 4 + 3] = down
                lastAcross = across
                lastDown = down
                filled++
            }
        }
        canvas.drawLines(runs, 0, filled * 4, stroke)
    }

    private fun drawSteps(canvas: Canvas, sight: Sight, group: Alike, chosen: Int?) {
        val wide = disc(group.isCrowned, sight.zoom.toDouble() / density)
        val disc = wide * density
        var count = 0
        var chosenAt = -1
        for (step in group.steps) {
            if (!sight.shows(seats.across[step], seats.down[step], around = disc)) continue
            if (step == chosen) chosenAt = count
            points[count++] = sight.across(seats.across[step])
            points[count++] = sight.down(seats.down[step])
        }
        if (count == 0) return

        val kind = colours.kinds[group.hue.ordinal]
        val locked = colours.locked[group.hue.ordinal]
        when (group.state) {
            StepState.Locked -> {
                val ring = max(LOCKED_RING * disc, THINNEST_RING * density)
                drawDiscs(canvas, count, disc, locked.ring)
                drawDiscs(canvas, count, disc - ring * 2, locked.fill)
                if (wide >= LOCKED_DOT_FROM) drawDiscs(canvas, count, LOCKED_DOT * disc, locked.dot)
            }
            StepState.UpNext -> {
                drawRings(canvas, count, disc, except = chosenAt)
                drawDiscs(canvas, count, disc, kind)
                drawDot(canvas, count, wide, group.isCrowned)
            }
            StepState.Done -> {
                drawDiscs(canvas, count, disc, kind)
                drawDot(canvas, count, wide, group.isCrowned)
            }
        }
    }

    private fun drawDot(canvas: Canvas, count: Int, wide: Float, isCrowned: Boolean) {
        if (wide >= DOT_FROM) drawDiscs(canvas, count, (if (isCrowned) CROWNED_DOT else DOT) * wide * density, colours.page)
    }

    // A point as wide as a disc and round is one.
    private fun drawDiscs(canvas: Canvas, count: Int, width: Float, colour: Color) {
        stroke.color = colour.toArgb()
        stroke.strokeWidth = width
        canvas.drawPoints(points, 0, count, stroke)
    }

    // The chosen step has another ring in the place of this one.
    private fun drawRings(canvas: Canvas, count: Int, disc: Float, except: Int) {
        val width = max(RING * disc, THINNEST_RING * density)
        stroke.color = colours.accent.toArgb()
        stroke.strokeWidth = width
        for (point in 0 until count step 2) {
            if (point != except) canvas.drawCircle(points[point], points[point + 1], ringRadius(disc, width), stroke)
        }
    }

    private fun drawChosen(canvas: Canvas, sight: Sight, step: Int) {
        val disc = disc(step, sight.zoom.toDouble() / density) * density
        val width = max(CHOSEN_RING * disc, THINNEST_CHOSEN_RING * density)

        stroke.color = colours.ink.toArgb()
        stroke.strokeWidth = width
        canvas.drawCircle(sight.across(seats.across[step]), sight.down(seats.down[step]), ringRadius(disc, width), stroke)
    }

    private fun ringRadius(disc: Float, width: Float) =
        (max(RING_AROUND * disc - width * 2, disc + RING_APART * density * 2) + width) / 2

    private companion object {
        val BOTH = booleanArrayOf(false, true)

        // How wide a step's disc is, in dp, where the measures above are taken.
        const val READABLE = 32f
    }
}

// The world as a camera shows it, in px, and which part of it is seen.
internal class Sight(stage: Stage, camera: Camera, density: Float, beyond: Float) {
    val zoom = (camera.zoom * density).toFloat()

    private val middleAcross = (stage.canvas.middleAcross * density).toFloat()
    private val middleDown = (stage.canvas.middleDown * density).toFloat()
    private val worldAcross = camera.across.toFloat()
    private val worldDown = camera.down.toFloat()

    // Of the world.
    private val aside = (stage.canvas.width / camera.zoom).toFloat() * beyond
    private val above = (stage.canvas.height / camera.zoom).toFloat() * beyond
    private val left = (camera.across - stage.canvas.middleAcross / camera.zoom).toFloat() - aside
    private val top = (camera.down - stage.canvas.middleDown / camera.zoom).toFloat() - above
    private val right = left + aside * 2 + (stage.canvas.width / camera.zoom).toFloat()
    private val bottom = top + above * 2 + (stage.canvas.height / camera.zoom).toFloat()

    fun across(x: Float) = (x - worldAcross) * zoom + middleAcross

    fun down(y: Float) = (y - worldDown) * zoom + middleDown

    // Whether a point, or anything within so many px around it, is seen.
    fun shows(x: Float, y: Float, around: Float): Boolean {
        val reach = around / zoom
        return x + reach >= left && x - reach <= right && y + reach >= top && y - reach <= bottom
    }

    fun meets(boxes: FloatArray, at: Int) =
        boxes[at] <= right && boxes[at + 2] >= left && boxes[at + 1] <= bottom && boxes[at + 3] >= top
}
