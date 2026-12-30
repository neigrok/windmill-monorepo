package works.windmill.roadmap.graph

import android.graphics.Typeface
import android.text.TextPaint
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import works.windmill.roadmap.kept.Addition
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.MapPicture
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.Marks
import works.windmill.roadmap.kept.NameSide
import works.windmill.roadmap.kept.NameType
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.StandingName
import works.windmill.roadmap.kept.StandingNames
import works.windmill.roadmap.kept.StepState

// How wide a name may be in dp, and how large a part of the canvas where its letters are larger.
private const val WIDEST = 160.0
private const val WIDEST_PART = 0.55

// The mark before the name of a step that opens a roadmap, and what stands between the two.
internal val MarkSize = 16.dp
private val MarkGap = 6.dp

// What is seen first has all its names at once: they are placed as though they had stood for so many ms already.
private const val HAVE_STOOD = 1_000L

// One line of words, as a phone draws it straight onto a canvas.
internal class Pen(style: TextStyle, typeface: Typeface, density: Density) {
    private val size = with(density) { style.fontSize.toPx() }

    private val paint = TextPaint(TextPaint.ANTI_ALIAS_FLAG or TextPaint.SUBPIXEL_TEXT_FLAG).apply {
        this.typeface = typeface
        textSize = size
        letterSpacing = with(density) { style.letterSpacing.toPx() } / size
    }

    // In px.
    val line = with(density) { style.lineHeight.toPx() }
    private val base = (line - paint.descent() - paint.ascent()) / 2

    fun width(words: String) = paint.measureText(words)

    fun draw(canvas: android.graphics.Canvas, words: String, left: Float, top: Float, colour: Int) {
        paint.color = colour
        canvas.drawText(words, left, top + base, paint)
    }
}

// How the names of a map are drawn here, and what is told of it to whoever places them.
internal class MapType(val name: Pen, val under: Pen, ruler: Pen, private val density: Density, widest: Double) {
    val measured = NameType(line = dp(name.line), widest = widest) { words -> DoubleArray(words.size) { dp(ruler.width(words[it])) } }

    fun additions(openings: List<Opening>) = openings.map {
        Addition(it.step, before = (MarkSize + MarkGap).value.toDouble(), underWidth = dp(under.width(it.words)), underHeight = dp(under.line))
    }

    private fun dp(px: Float) = with(density) { px.toDp().value.toDouble() }
}

// A step that opens a roadmap, and how far that one is.
internal data class Opening(val step: Int, val words: String)

@Composable
internal fun mapType(canvasWidth: Double): MapType {
    val density = LocalDensity.current
    val fonts = LocalFontFamilyResolver.current
    val name = MaterialTheme.typography.labelLarge
    val under = MaterialTheme.typography.bodySmall

    return remember(density, fonts, name, under, canvasWidth) {
        val pen = { style: TextStyle ->
            Pen(style, fonts.resolve(style.fontFamily, checkNotNull(style.fontWeight)).value as Typeface, density)
        }
        val larger = with(density) { name.fontSize.toDp() / name.fontSize.value.dp }

        // The names are measured away from the thread that draws them, so with a pen of their own.
        MapType(pen(name), pen(under), ruler = pen(name), density, max(WIDEST, min(WIDEST * larger, canvasWidth * WIDEST_PART)))
    }
}

// The names as they were placed last, and the camera that this was for. They ride along with their steps until they are placed anew.
internal class Riding(val standing: StandingNames, val camera: Camera, val map: MapPicture)

@Stable
internal class MapNames {
    var riding by mutableStateOf<Riding?>(null)
        private set

    // Places the names again whenever the map has moved, and when one of them is due to come or go.
    suspend fun follow(map: MapPicture, type: NameType, moment: () -> NamesMoment?) {
        val names = map.names(type)
        var last = riding?.standing
        while (true) {
            val at = moment() ?: snapshotFlow(moment).filterNotNull().first()
            val now = withFrameMillis { it } + HAVE_STOOD
            val before = last ?: names.place(at, now - HAVE_STOOD, last = null)
            val placed = names.place(at, now, before)
            riding = Riding(placed, at.camera, map)
            last = placed

            val due = placed.changesAt
            if (due == null) {
                snapshotFlow(moment).first { it != at }
            } else {
                while (moment() == at && withFrameMillis { it } + HAVE_STOOD < due) Unit
            }
        }
    }
}

// Draws the names over the steps, each as far from its disc as it was placed.
internal class NameSketch(
    private val type: MapType,
    private val colours: MapColours,
    openings: List<Opening>,
    private val mark: Painter,
    private val marks: Marks? = null,
) {
    private val under = openings.associate { it.step to it.words }
    private val quiet = ColorFilter.tint(colours.quietInk)

    fun draw(scope: DrawScope, riding: Riding, sketch: MapSketch, stage: Stage, camera: Camera) {
        val seats = riding.map.seats
        for (name in riding.standing.names) {
            if (name.waits) continue

            val x = seats.across[name.step].toDouble()
            val y = seats.down[name.step].toDouble()
            // A disc that has grown since pushes its name away.
            val grown = (sketch.disc(name.step, camera.zoom) - sketch.disc(name.step, riding.camera.zoom)) / 2.0
            val left = name.left + stage.across(camera, x) - stage.across(riding.camera, x) + when (name.side) {
                NameSide.Below, NameSide.Above -> 0.0
                NameSide.Right -> grown
                NameSide.Left -> -grown
            }
            val top = name.top + stage.down(camera, y) - stage.down(riding.camera, y) + when (name.side) {
                NameSide.Below -> grown
                NameSide.Above -> -grown
                NameSide.Right, NameSide.Left -> 0.0
            }

            val ink = when {
                marks?.steps?.get(name.step) == Mark.Comes -> colours.accent
                riding.map.state(name.step) == StepState.Locked -> colours.quietInk
                else -> colours.ink
            }
            scope.draw(name, (left * scope.density).toFloat(), (top * scope.density).toFloat(), ink.toArgb())
        }
    }

    private fun DrawScope.draw(name: StandingName, left: Float, top: Float, ink: Int) {
        val canvas = drawContext.canvas.nativeCanvas
        val words = under[name.step]
        val before = if (words == null) 0f else (MarkSize + MarkGap).toPx()
        val pad = PAD.toPx()
        val width = (name.width * density).toFloat()

        // Beside its disc a name begins or ends there, and over or under it stands in the middle.
        for (at in name.lines.indices) {
            val line = type.name.width(name.lines[at]) + if (at == 0) before else 0f
            val inset = when (name.side) {
                NameSide.Below, NameSide.Above -> (width - line) / 2
                NameSide.Right -> pad
                NameSide.Left -> width - pad - line
            }
            val lineTop = top + at * type.name.line

            if (at == 0 && words != null) drawMark(left + inset, lineTop + (type.name.line - MarkSize.toPx()) / 2)
            type.name.draw(canvas, name.lines[at], left + inset + if (at == 0) before else 0f, lineTop, ink)
        }
        if (words.isNullOrEmpty()) return

        val line = type.under.width(words)
        val inset = when (name.side) {
            NameSide.Below, NameSide.Above -> (width - line) / 2
            NameSide.Right -> pad + before
            NameSide.Left -> width - pad - line
        }
        type.under.draw(canvas, words, left + inset, top + name.lines.size * type.name.line, colours.quietInk.toArgb())
    }

    private fun DrawScope.drawMark(left: Float, top: Float) = translate(left, top) {
        with(mark) { draw(Size(MarkSize.toPx(), MarkSize.toPx()), colorFilter = quiet) }
    }

    private companion object {
        // What stands around the words in a name's box.
        val PAD = 4.dp
    }
}
