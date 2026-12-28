package works.windmill.roadmap.graph

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.RenderNode
import androidx.compose.ui.graphics.Color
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
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapFake

@RunWith(RobolectricTestRunner::class)
class MapSketchTest {
    private val canvas = GraphCanvas(width = 400.0, height = 800.0, left = 0.0, top = 64.0, right = 0.0, bottom = 68.0, disc = 32.0)

    private val colours = MapColours(
        page = Color.White,
        ink = Color.Black,
        quietInk = Color.Gray,
        accent = Color.Red,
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
