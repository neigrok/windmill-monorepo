package works.windmill.roadmap.graph

import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Path
import android.graphics.drawable.Drawable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import kotlin.math.max
import kotlin.math.roundToInt
import works.windmill.design.R as Design
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.Marks
import works.windmill.roadmap.kept.Seats

// Figma draws a step 32 dp wide, and these are parts of that: a new step's ring, its dashes and what is between them, and
// its symbol.
private const val RING = 3f / 32
private const val RING_DASH = 1f / 8
private const val RING_GAP = 1f / 12
private const val PLUS = 0.5f

// As wide as the ring around a step that is up next.
private const val VEIL = 48f / 32

// The badge at a step's shoulder: how far out it stands, and how wide it is.
private const val SHOULDER = 0.36f
private const val BADGE = 0.48f

// How much of a badge its symbol leaves free on each side.
private const val AROUND_SYMBOL = 0.24f

// In dp, where the map is as large as Figma draws it.
private const val LINK = 2f
private const val LINK_DASH = 6f
private const val LINK_GAP = 5f
private const val LINK_DOT = 0.5f
private const val LINK_BADGE = 18f
private const val THINNEST = 1.5f

// Draws over a map what a proposal does to it: what comes in the accent and dashed, what goes behind a veil and dotted.
internal class MarkSketch(
    private val seats: Seats,
    private val marks: Marks,
    private val colours: MapColours,
    private val symbols: MarkSymbols,
    private val density: Float,
) {
    private val marked = marks.steps.indices.filter { marks.steps[it] != Mark.Stays }
    private val coming = marks.links.indices.filter { marks.links[it] == Mark.Comes }
    private val going = marks.links.indices.filter { marks.links[it] == Mark.Goes }

    private val path = Path()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
    }

    fun drawsStep(step: Int) = marks.steps[step] == Mark.Comes

    fun drawsLink(link: Int) = marks.links[link] != Mark.Stays

    fun drawLinks(canvas: Canvas, sight: Sight, scale: Float) {
        drawLinks(canvas, sight, scale, coming, colours.accent, LINK_DASH)
        drawLinks(canvas, sight, scale, going, colours.quietInk, LINK_DOT)

        for (link in going) {
            if (!sight.meets(seats.boxes, link * 4)) continue

            // The middle of its curve.
            val across = (seats.across[seats.from[link]] + seats.across[seats.to[link]]) / 4 + seats.bendAcross[link] / 2
            val down = (seats.down[seats.from[link]] + seats.down[seats.to[link]]) / 4 + seats.bendDown[link] / 2
            drawBadge(canvas, sight.across(across), sight.down(down), LINK_BADGE * scale, colours.quietInk, symbols.remove)
        }
    }

    private fun drawLinks(canvas: Canvas, sight: Sight, scale: Float, links: List<Int>, colour: Color, dash: Float) {
        path.rewind()
        for (link in links) {
            if (!sight.meets(seats.boxes, link * 4)) continue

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
        if (path.isEmpty) return

        stroke.color = colour.toArgb()
        stroke.strokeWidth = max(LINK * scale, THINNEST * density)
        stroke.pathEffect = DashPathEffect(floatArrayOf(dash * scale, LINK_GAP * scale), 0f)
        canvas.drawPath(path, stroke)
    }

    // `disc` is how wide a step's is drawn, in px.
    fun drawSteps(canvas: Canvas, sight: Sight, disc: (step: Int) -> Float) {
        for (step in marked) {
            val wide = disc(step)
            if (!sight.shows(seats.across[step], seats.down[step], around = wide)) continue

            val across = sight.across(seats.across[step])
            val down = sight.down(seats.down[step])
            when (marks.steps[step]) {
                Mark.Stays -> Unit
                Mark.Comes -> drawNew(canvas, across, down, wide)
                Mark.Changes -> drawAtShoulder(canvas, across, down, wide, colours.accent, symbols.edit)
                Mark.Goes -> {
                    fill.color = colours.veil.toArgb()
                    canvas.drawCircle(across, down, VEIL * wide / 2, fill)
                    drawAtShoulder(canvas, across, down, wide, colours.quietInk, symbols.remove)
                }
            }
        }
    }

    private fun drawNew(canvas: Canvas, across: Float, down: Float, wide: Float) {
        fill.color = colours.softAccent.toArgb()
        canvas.drawCircle(across, down, wide / 2, fill)

        stroke.color = colours.accent.toArgb()
        stroke.strokeWidth = max(RING * wide, THINNEST * density)
        stroke.pathEffect = DashPathEffect(floatArrayOf(RING_DASH * wide, RING_GAP * wide), 0f)
        canvas.drawCircle(across, down, wide / 2, stroke)

        drawSymbol(canvas, across, down, PLUS * wide, colours.accent, symbols.add)
    }

    private fun drawAtShoulder(canvas: Canvas, across: Float, down: Float, wide: Float, colour: Color, symbol: Drawable) =
        drawBadge(canvas, across + SHOULDER * wide, down - SHOULDER * wide, BADGE * wide, colour, symbol)

    private fun drawBadge(canvas: Canvas, across: Float, down: Float, wide: Float, colour: Color, symbol: Drawable) {
        fill.color = colour.toArgb()
        canvas.drawCircle(across, down, wide / 2, fill)
        drawSymbol(canvas, across, down, wide * (1 - AROUND_SYMBOL * 2), colours.page, symbol)
    }

    private fun drawSymbol(canvas: Canvas, across: Float, down: Float, wide: Float, colour: Color, symbol: Drawable) {
        val half = wide / 2
        symbol.setTint(colour.toArgb())
        symbol.setBounds((across - half).roundToInt(), (down - half).roundToInt(), (across + half).roundToInt(), (down + half).roundToInt())
        symbol.draw(canvas)
    }
}

// The symbols of the marks, which are this map's alone, since each time they are drawn they have another size and colour.
internal class MarkSymbols(val add: Drawable, val edit: Drawable, val remove: Drawable)

@Composable
internal fun rememberMarkSymbols(): MarkSymbols {
    val context = LocalContext.current

    return remember(context) {
        val symbol = { id: Int -> checkNotNull(context.getDrawable(id)).mutate() }
        MarkSymbols(symbol(Design.drawable.add), symbol(Design.drawable.edit), symbol(Design.drawable.remove))
    }
}
