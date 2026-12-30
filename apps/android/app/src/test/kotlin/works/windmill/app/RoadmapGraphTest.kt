package works.windmill.app

import java.io.File
import kotlin.time.measureTimedValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Ignore
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.roadmap.kept.Addition
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.GraphCanvas
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.NameType
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.kept.TypedLine

// The map of a roadmap over the library and a store of its own, as in the app.
class RoadmapGraphTest {
    @get:Rule
    val phone = TemporaryFolder()

    private suspend fun CoroutineScope.keeper(): RoadmapKeeper {
        val (backedUp, leftOut) = listOf<File>(phone.newFolder("backed_up"), phone.newFolder("left_out"))
        val start = DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")
        val device = PhoneDevice({ Device(start) }) { throw AssertionError("${it.call} failed") }

        return RoadmapKeeper(StoredRoadmap(device), NobodyShares, this).also { keeper ->
            keeper.look()
            coroutineContext.job.children.forEach { it.join() }
        }
    }

    private suspend fun RoadmapKeeper.plant(title: String, text: String): String {
        val id = checkNotNull(newRoadmapId())
        create(NewRoadmap(id, title, readPlan(text, into = null)))
        return id
    }

    private suspend fun RoadmapKeeper.graph(id: String, earlier: Graph? = null): Graph {
        val opening = checkNotNull(roadmap).roadmaps.open(id)
        return checkNotNull((opening as Opening.Read).roadmap.graph(earlier))
    }

    private fun Graph.said() = seats.walk.map { "${steps(listOf(it)).single().title}, ${state(it)}, ${hue(it)}" }

    private val canvas = GraphCanvas(width = 400.0, height = 800.0, left = 0.0, top = 100.0, right = 0.0, bottom = 60.0, disc = 32.0)

    // Every letter is 7 dp wide.
    private val type = NameType(line = 20.0, widest = 160.0) { words -> DoubleArray(words.size) { words[it].length * 7.0 } }

    @Test
    fun `a mark keeps every seat, and a new step seats them anew`() = runBlocking {
        val keeper = keeper()
        val id = keeper.plant("Original roadmap", "- Big task\n  - Small task\n- Last task\n")
        val first = keeper.graph(id)
        val said = first.said()
        assertEquals(4, said.size)
        assertEquals("Original roadmap, UpNext, Terracotta", said.first())
        assertEquals("only the start follows none", listOf(first.seats.walk[0]), first.seats.crowned.indices.filter { first.seats.crowned[it] })

        val start = first.steps(listOf(first.seats.walk[0])).single().id
        keeper.mark(id, start, isDone = true)
        val marked = keeper.graph(id, first)
        assertSame(first.seats, marked.seats)
        assertEquals("Original roadmap, Done, Terracotta", marked.said().first())
        assertEquals("the earlier moment stands", said, first.said())

        val step = checkNotNull(keeper.newStepId(id))
        keeper.create(NewStep(step, id, "Other task", requires = listOf(start)))
        val grown = keeper.graph(id, marked)
        assertNotSame(first.seats, grown.seats)
        assertEquals(listOf(5, StepState.UpNext, Hue.Sky), grown.run { listOf(seats.count, state(place(step)!!), hue(place(step)!!)) })
    }

    @Test
    fun `a name, a kind and a link from a step's page seat the Graph anew, and what stands beside the step does not`() = runBlocking {
        val keeper = keeper()
        val id = keeper.plant("Original roadmap", "- Big task\n  - Small task\n- Last task\n")
        val step = keeper.idOf(id, "Last task")
        val big = keeper.idOf(id, "Big task")
        var last = keeper.graph(id)

        val beside = listOf(
            StepWords(note = Typed("Ask the neighbour", "")),
            StepWords(description = Typed("All day", "")),
            StepWords(line = TypedLine(LineTarget.NewSubtask, Typed("Buy nails", ""))),
        )
        for (words in beside) {
            assertTrue(keeper.save(id, step, words, left = StepWords()) is Ended.Made)
            val now = keeper.graph(id, last)
            assertSame(last.seats, now.seats)
            last = now
        }

        val changes = listOf(
            "Renamed, Locked, Terracotta" to suspend { keeper.save(id, step, StepWords(name = Typed("Renamed", "Last task")), left = StepWords()) },
            "Renamed, Locked, Plum" to suspend { keeper.change(id, step, StepChange.Recolour(Hue.Plum)) },
            "Renamed, Locked, Plum" to suspend { keeper.change(id, step, StepChange.Require(big, isLinked = true)) },
        )
        for ((said, change) in changes) {
            assertTrue(change() is Ended.Made)
            val now = keeper.graph(id, last)
            assertNotSame(last.seats, now.seats)
            assertTrue("${now.said()}", said in now.said())
            last = now
        }
    }

    @Test
    fun `a kind keeps the seats when it is named, and seats its steps anew when it is recoloured`() = runBlocking {
        val keeper = keeper()
        val id = keeper.plant("Original roadmap", "- Big task\n  - Small task\n- Last task\n")
        val terracotta = checkNotNull(checkNotNull(keeper.open(id).about()).wearer(Hue.Terracotta)).key
        val first = keeper.graph(id)

        assertEquals(done, keeper.change(id, RoadmapChange.NameKind(terracotta, "House")))
        val named = keeper.graph(id, first)
        assertSame(first.seats, named.seats)
        assertEquals("House", named.steps(listOf(0)).single().kind.name)

        assertEquals(done, keeper.change(id, RoadmapChange.RecolourKind(terracotta, Hue.Plum)))
        val plum = keeper.graph(id, named)
        assertNotSame(first.seats, plum.seats)
        assertEquals("Original roadmap, UpNext, Plum", plum.said().first())
    }

    @Test
    fun `the whole roadmap stands between the bar and the foot, and its names where they are told`() = runBlocking {
        val keeper = keeper()
        val id = keeper.plant("Original roadmap", "- Big task\n  - Small task\n- Last task\n")
        val graph = keeper.graph(id)
        val framing = graph.framing(canvas)
        val whole = framing.whole
        assertEquals(listOf(32.0, 80.0), listOf(framing.readable, framing.ceiling).map { it * graph.seats.disc.width }.map { Math.round(it).toDouble() })

        val seats = graph.seats
        val down = seats.down.map { (it - whole.down) * whole.zoom + canvas.middleDown }
        assertTrue("$down", down.all { it in 100.0..740.0 })

        val names = graph.names(type)
        val moment = NamesMoment(canvas, whole, selected = null, additions = emptyList())
        val coming = names.place(moment, now = 0, last = null)
        assertTrue(coming.names.all { it.waits })
        val standing = names.place(moment, now = checkNotNull(coming.changesAt), coming)
        assertEquals(setOf("Original roadmap", "Big task", "Small task", "Last task"), standing.names.map { it.lines.single() }.toSet())
        assertTrue(standing.names.none { it.waits })

        // The map moved aside, and every name with it.
        val moved = names.place(moment.copy(camera = whole.copy(across = whole.across + 20 / whole.zoom)), now = 1_000, standing)
        val before = standing.names.associate { it.step to it.left }
        assertTrue(moved.names.isNotEmpty())
        for (name in moved.names) assertEquals(before.getValue(name.step) - 20, name.left, 0.01)
    }

    @Test
    fun `a name that holds a mark and a line under it takes the room for both`() = runBlocking {
        val keeper = keeper()
        val id = keeper.plant("Original roadmap", "")
        val graph = keeper.graph(id)
        val names = graph.names(type)
        val moment = NamesMoment(canvas, Camera(0.0, 0.0, 1.0), selected = 0, additions = emptyList())
        val plain = names.place(moment, now = 0, last = null).names.single()
        val wider = names.place(moment.copy(additions = listOf(Addition(0, 22.0, 30.0, 16.0))), now = 0, last = null).names.single()

        assertEquals(listOf(22.0, 16.0), listOf(wider.width - plain.width, wider.height - plain.height))
        assertEquals("the selected step's name does not wait", false, plain.waits)
    }

    @Test
    @Ignore("tells times, and holds nothing")
    fun `how long five thousand steps take`() = runBlocking {
        val keeper = keeper()
        val lines = (1 until 5_000).joinToString("\n") { "${"  ".repeat(listOf(0, 1, 2, 2, 1, 2, 3, 3)[it % 8])}- Step $it of a long roadmap" }
        val id = keeper.plant("Five thousand steps", lines)

        suspend fun <T> timed(name: String, act: suspend () -> T): T {
            val (value, first) = measureTimedValue { act() }
            val again = List(9) { measureTimedValue { act() }.duration }.sorted()
            println("$name: first $first, then ${again[4]}")
            return value
        }

        val opened = (checkNotNull(keeper.roadmap).roadmaps.open(id) as Opening.Read).roadmap
        val graph = timed("the map, seated anew") { checkNotNull(opened.graph(null)) } as StoredGraph
        timed("the map after another, with its seats") { opened.graph(graph) }
        timed("its seats across the binding, flat") { graph.held.picture().seats() }
        timed("its steps across the binding, a record each") { graph.held.steps(List(graph.seats.count) { it.toUInt() }) }
        timed("a window of 50 rows") { graph.steps(List(50) { it }) }

        val whole = graph.framing(canvas).whole
        val names = timed("its names, wrapped and measured by a table") { graph.names(type) }
        val far = NamesMoment(canvas, whole, selected = null, additions = emptyList())
        val near = NamesMoment(canvas, whole.copy(zoom = graph.framing(canvas).readable), selected = null, additions = emptyList())
        timed("names placed, all steps in view") { names.place(far, now = 0, last = null) }
        timed("names placed, near") { names.place(near, now = 0, last = null) }

        val start = graph.steps(listOf(graph.seats.walk[0])).single().id
        var isDone = false
        timed("a mark, until the map after it") {
            isDone = !isDone
            keeper.mark(id, start, isDone)
            keeper.graph(id, graph)
        }
        Unit
    }
}
