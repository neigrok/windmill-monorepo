package works.windmill.roadmap.graph

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.RenderNode
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas as ComposeCanvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.painter.ColorPainter
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.sp
import java.time.Instant
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.time.measureTime
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Ignore
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.GraphCanvas
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.NameSide
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.proposedGraph

@RunWith(RobolectricTestRunner::class)
class MapSketchTest {
    private val canvas = GraphCanvas(width = 400.0, height = 800.0, left = 0.0, top = 64.0, right = 0.0, bottom = 68.0, disc = 32.0)

    private val colours = MapColours(
        page = Color.White,
        ink = Color.Black,
        quietInk = Color.Gray,
        accent = Color.Red,
        softAccent = Color.Magenta,
        veil = Color.White,
        link = Color.Gray,
        litLink = Color.Blue,
        kinds = Hue.entries.map { Color.Green },
        locked = Hue.entries.map { LockedColours(Color.LightGray, Color.Gray, Color.DarkGray) },
    )

    private fun graph(steps: List<FakeStep>): Graph = runBlocking {
        val store = RoadmapFake(listOf(FakeRoadmap("big", "Big roadmap", steps)))
        checkNotNull((store.moment.open("big") as Opening.Read).roadmap.graph(earlier = null))
    }

    // As a sunflower has its seeds.
    private fun field(count: Int) = List(count) { at ->
        val turn = at * PI * (3 - sqrt(5.0))
        val far = 45 * sqrt(at.toDouble())
        FakeStep(
            "$at",
            hue = Hue.entries[at % 6],
            after = if (at == 0) emptySet() else setOf("${(at - 1) / 3}"),
            doneAt = Instant.EPOCH.takeIf { at < count / 3 },
            seat = (far * cos(turn)).toFloat() to (far * sin(turn)).toFloat(),
        )
    }

    private fun pixels(draw: (Canvas) -> Unit): IntArray {
        val bitmap = Bitmap.createBitmap(400, 800, Bitmap.Config.ARGB_8888)
        draw(Canvas(bitmap))
        return IntArray(400 * 800).also { bitmap.getPixels(it, 0, 400, 0, 0, 400, 800) }
    }

    @Test
    fun `a disc, a ring and a link stand where the camera has them`() {
        val graph = graph(
            listOf(
                FakeStep("one", seat = 0f to 0f, doneAt = Instant.EPOCH),
                FakeStep("two", seat = 0f to 200f, after = setOf("one")),
            ),
        )
        val stage = Stage(canvas, graph.framing(canvas), graph.seats.bounds)
        val drawn = pixels { MapSketch(graph, colours, density = 1f).draw(it, stage, Camera(0.0, 100.0, 1.0), chosen = 1) }
        val at = { across: Int, down: Int -> Color(drawn[down * 400 + across]) }

        val middle = canvas.middleDown.toInt()
        assertEquals("the dot of the first", Color.White, at(200, middle - 100))
        assertEquals("its disc, which is a crowned one", Color.Green, at(200 + 27, middle - 100))
        assertEquals("the lit link", Color.Blue, at(200, middle))
        assertEquals("the ring of the chosen one", Color.Black, at(200 + 24, middle + 100))
        assertEquals("nothing beside it", Color.Transparent, at(200 + 30, middle + 100))
    }

    @Test
    fun `what a proposal brings is dashed in the accent, and what it takes lies behind a veil`() {
        val steps = listOf(
            FakeStep("one", seat = 0f to 0f, doneAt = Instant.EPOCH),
            FakeStep("changed", seat = -100f to 0f),
            FakeStep("gone", seat = 100f to 0f),
            FakeStep("new", seat = 0f to 200f, after = setOf("one")),
        )
        val drawnFor = runBlocking {
            val marks = mapOf("changed" to Mark.Changes, "gone" to Mark.Goes, "new" to Mark.Comes)
            proposedGraph(FakeRoadmap("big", "Big roadmap", steps), marks, mapOf(("one" to "new") to Mark.Comes))
        }
        val (map, marks) = drawnFor.map to drawnFor.marks
        val nothing = ColorDrawable(Color.Transparent.toArgb())
        val sketch = MarkSketch(map.seats, marks, colours, MarkSymbols(nothing, nothing, nothing), density = 1f)
        val stage = Stage(canvas, map.framing(canvas), map.seats.bounds)
        val drawn = pixels { MapSketch(map, colours, density = 1f, sketch).draw(it, stage, Camera(0.0, 100.0, 1.0), chosen = null) }
        val at = { across: Int, down: Int -> Color(drawn[down * 400 + across]) }

        val top = canvas.middleDown.toInt() - 100
        val bottom = top + 200
        assertEquals("a new step", Color.Magenta, at(200 + 10, bottom))
        assertEquals("one that stays", Color.Green, at(200 + 20, top))
        assertEquals("one that changes", listOf(Color.Green, Color.Red), listOf(at(100 + 20, top), at(100 + 21, top - 21)))
        assertEquals("one that goes", listOf(Color.White, Color.Gray), listOf(at(300 + 20, top), at(300 + 21, top - 21)))

        val link = (top + 40..bottom - 40).map { at(200, it) }.toSet()
        val seen = listOf(Color.Red, Color.Transparent, Color.Blue).map { it in link }
        assertEquals("dashes, and nothing between them", listOf(true, true, false), seen)
    }

    @Test
    fun `what is out of sight is not drawn, and what reaches in is`() {
        val graph = graph(field(400))
        val stage = Stage(canvas, graph.framing(canvas), graph.seats.bounds)
        val sketch = MapSketch(graph, colours, density = 1f)
        val near = Camera(120.0, 60.0, 1.0)

        val inView = (0 until 400).count { step ->
            val across = stage.across(near, graph.seats.across[step].toDouble())
            val down = stage.down(near, graph.seats.down[step].toDouble())
            across in 0.0..400.0 && down in 0.0..800.0
        }
        assertEquals(inView, sketch.stepsInView(stage, near))
        assertTrue("$inView", inView in 40..200)

        // Drawn with all that lies around it, the canvas itself looks the same but for the smoothing of an edge.
        val alone = pixels { sketch.draw(it, stage, near, chosen = null) }
        val withAll = pixels { sketch.draw(it, stage, near, chosen = null, beyond = 10f) }
        val other = alone.indices.count { at -> abs((alone[at] ushr 24) - (withAll[at] ushr 24)) > 32 }
        assertTrue("$other pixels are another's", other < 20)
    }

    @Test
    fun `where many links are in view they bend as a few do`() {
        for (links in listOf(1, 600)) {
            val steps = List(links) { FakeStep("$it", seat = 100f to 0f, after = setOf("start")) }
            val graph = graph(listOf(FakeStep("start", seat = -100f to 0f, doneAt = Instant.EPOCH)) + steps)
            val stage = Stage(canvas, graph.framing(canvas), graph.seats.bounds)
            val drawn = pixels { MapSketch(graph, colours, density = 1f).draw(it, stage, Camera(0.0, 0.0, 1.0), chosen = null) }

            val middle = canvas.middleDown.toInt()
            val seen = listOf(0, 5).map { below -> Color(drawn[(middle + below) * 400 + 200]) }
            assertEquals("$links links", listOf(Color.Transparent, Color.Blue), seen)
        }
    }

    @Test
    fun `a name rides along with its step until it is placed anew`() = runBlocking {
        val steps = NameSide.entries.mapIndexed { at, side ->
            FakeStep("$at", "Task $at", nameAt = side, seat = (at % 2 * 150f) to (at / 2 * 150f))
        }
        val graph = graph(steps)
        val stage = Stage(canvas, graph.framing(canvas), graph.seats.bounds)
        val sketch = MapSketch(graph, colours, density = 1f)
        val pen = Pen(TextStyle(fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = 0.1.sp), Typeface.DEFAULT, Density(1f))
        val type = MapType(pen, pen, ruler = pen, Density(1f), widest = 160.0)
        val nameSketch = NameSketch(type, colours, openings = emptyList(), mark = ColorPainter(Color.Black))
        val names = graph.names(type.measured)

        suspend fun riding(camera: Camera): Riding {
            val moment = NamesMoment(canvas, camera, selected = null, additions = emptyList())
            return Riding(names.place(moment, now = 0, last = null), camera, graph)
        }
        val before = riding(Camera(75.0, 75.0, 0.8))
        val now = Camera(60.0, 90.0, 1.0)
        val (rides, placed) = listOf(before, riding(now)).map { riding ->
            pixels {
                CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, ComposeCanvas(it), Size(400f, 800f)) {
                    nameSketch.draw(this, riding, sketch, stage, now)
                }
            }
        }

        assertTrue(placed.count { it != 0 } > 400)
        assertEquals(0, placed.indices.count { abs((placed[it] ushr 24) - (rides[it] ushr 24)) > 32 })
    }

    @Test
    @Ignore("tells times, and holds nothing")
    fun `how long a frame of five thousand steps takes`() {
        val graph = graph(field(5_000))
        val stage = Stage(canvas, graph.framing(canvas), graph.seats.bounds)
        val told = { name: String, act: () -> Unit ->
            repeat(200) { act() }
            println("$name: ${List(101) { measureTime(act) }.sorted()[50]}")
        }

        told("the sketch, made anew after a mark") { MapSketch(graph, colours, density = 2.6f) }
        val sketch = MapSketch(graph, colours, density = 2.6f)
        val node = RenderNode("map").apply { setPosition(0, 0, 1_080, 2_160) }
        val bitmap = Bitmap.createBitmap(1_080, 2_160, Bitmap.Config.ARGB_8888)

        for ((name, zoom) in listOf("whole" to stage.framing.whole.zoom, "half way" to 0.4, "at rest" to 0.85, "near" to 2.0)) {
            val camera = Camera(0.0, 0.0, zoom)
            val seen = sketch.stepsInView(stage, camera)
            told("$name, $seen steps in view, handed to the phone") {
                sketch.draw(node.beginRecording(), stage, camera, chosen = null)
                node.endRecording()
            }
            told("$name, painted by the processor") { sketch.draw(Canvas(bitmap), stage, camera, chosen = null) }
        }
    }
}
