package works.windmill.app

import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.NameType
import works.windmill.roadmap.kept.Names
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.StandingNames

class PlantedStep(val title: String, val after: String?, val hue: Hue, val isDone: Boolean = false)

// A roadmap in the library's own store, whose steps go by their titles: how far a link bends is drawn out of their ids. A
// picture is taken once nothing is awaited any more, and knows only of what the main thread awaits, so all that is asked
// is answered on that.
fun plantedRoadmap(title: String, steps: List<PlantedStep>): Roadmap = runBlocking {
    val folder = Files.createTempDirectory("planted").toFile()
    val (backedUp, leftOut) = listOf("backed_up", "left_out").map { File(folder, it).apply { mkdir() } }
    val start = DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")
    val device = PhoneDevice({ Device(start) }) { throw AssertionError("${it.call} failed") }

    val keeper = RoadmapKeeper(StoredRoadmap(device), NobodyShares, this)
    keeper.look()
    coroutineContext.job.children.forEach { it.join() }
    val id = checkNotNull(keeper.newRoadmapId())
    suspend fun chosen(choice: Choice): Chosen {
        val opening = checkNotNull(keeper.roadmap).roadmaps.open(id) as Opening.Read
        return opening.roadmap.board(BoardQuery()).chosen(choice)
    }

    keeper.create(NewRoadmap(id, title, plan = null))
    for (step in steps) {
        keeper.create(NewStep(step.title, id, step.title, requires = listOfNotNull(step.after)))
        keeper.recolour(id, chosen(Choice(setOf(step.title))), step.hue)
        if (step.isDone) keeper.mark(id, step.title, isDone = true)
    }

    // The first step that every roadmap is made with has an id of its own.
    val others = chosen(Choice(steps.map { it.title }.toSet(), isAllBut = true))
    keeper.delete((keeper.deletionOfSteps(id, others) as Ended.Made).value)

    val roadmap = checkNotNull(keeper.roadmap)
    folder.deleteOnExit()
    Roadmap(AtOnce(roadmap.roadmaps), roadmap.work)
}

private class AtOnce(private val roadmaps: Roadmaps) : Roadmaps by roadmaps {
    override suspend fun open(roadmap: String) = runBlocking {
        when (val opening = roadmaps.open(roadmap)) {
            is Opening.Read -> Opening.Read(OpenAtOnce(opening.roadmap))
            is Opening.OnItsWay, Opening.Gone, Opening.Unread -> opening
        }
    }
}

private class OpenAtOnce(private val roadmap: OpenRoadmap) : OpenRoadmap by roadmap {
    override suspend fun board(query: BoardQuery) = runBlocking { roadmap.board(query) }

    override suspend fun graph(earlier: Graph?) = runBlocking { roadmap.graph((earlier as GraphAtOnce?)?.graph)?.let(::GraphAtOnce) }
}

private class GraphAtOnce(val graph: Graph) : Graph by graph {
    override suspend fun names(type: NameType): Names {
        val names = runBlocking { graph.names(type) }

        return object : Names {
            override suspend fun place(moment: NamesMoment, now: Long, last: StandingNames?) = runBlocking { names.place(moment, now, last) }
        }
    }
}
