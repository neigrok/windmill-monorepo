package works.windmill.app

import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.job
import org.junit.Assert.assertEquals
import org.junit.rules.TemporaryFolder
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.design.over.ReportTrouble
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Block
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.Board
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.HalfMadeStep
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.NewStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapLink
import works.windmill.roadmap.kept.RoadmapReport
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepWords
import works.windmill.roadmap.kept.Steps
import works.windmill.roadmap.kept.Typed

// A store that opens or not, and ends a write as it is told, whether it wrote or not.
internal class Unsteady(val shelf: RoadmapShelf) : RoadmapShelf by shelf {
    var opens = true
    var writes = true
    var isKnown = true

    // Whether it shows folders of one name as one until they are settled, and how often that was asked.
    var hasTwins = false
    var settlings = 0
    var lists = 0
    var reads = 0

    // What the rest of the list waits for, where the network comes and goes without a word of any store.
    var awaits: Awaits? = null

    override suspend fun list(): ListMoment? {
        lists++
        return if (opens) shelf.list()?.let(::ReadList) else null
    }

    override suspend fun open(roadmap: String): Asked {
        reads++

        return when (val asked = if (opens) shelf.open(roadmap) else Asked.Unread) {
            is Asked.Read -> Asked.Read(Moment(asked.moment))
            is Asked.OnItsWay, Asked.Unread, Asked.Gone -> asked
        }
    }

    override suspend fun keep(roadmap: OpenRoadmap, step: String, words: StepWords) = ended { shelf.keep(roadmap, step, words) }

    override suspend fun keep(roadmap: OpenRoadmap, step: HalfMadeStep) = ended { shelf.keep(roadmap, step) }

    private inner class ReadList(private val list: ListMoment) : ListMoment by list {
        override val awaits = this@Unsteady.awaits

        override suspend fun create(roadmap: NewRoadmap) = ended { list.create(roadmap) }

        override suspend fun delete(roadmap: String) = ended { list.delete(roadmap) }

        override val hasTwins = this@Unsteady.hasTwins

        override suspend fun file(roadmap: String, folder: String?) = ended { list.file(roadmap, folder) }

        override suspend fun createFolder(name: String, roadmap: String?) = ended { list.createFolder(name, roadmap) }

        override suspend fun settleFolders(): RoadmapEnd<Unit> {
            settlings++

            return ended {
                this@Unsteady.hasTwins = false
                list.settleFolders()
            }
        }

        override suspend fun renameFolder(folder: String, name: String) = ended { list.renameFolder(folder, name) }

        override suspend fun writeGuide(folder: String, words: Typed) = ended { list.writeGuide(folder, words) }

        override suspend fun deleteFolder(folder: String, roadmaps: List<String>) = ended { list.deleteFolder(folder, roadmaps) }

        override suspend fun discard(changes: Set<String>) = ended { list.discard(changes) }
    }

    private inner class Moment(private val moment: RoadmapMoment) : RoadmapMoment by moment {
        override suspend fun stepsSince(earlier: RoadmapMoment) = moment.stepsSince((earlier as Moment).moment)

        override suspend fun mark(step: String, isDone: Boolean) = ended { moment.mark(step, isDone) }

        override suspend fun create(step: NewStep) = ended { moment.create(step) }

        override suspend fun recolour(steps: Set<String>, hue: Hue) = ended { moment.recolour(steps, hue) }

        override suspend fun save(step: String, saved: StepWords, left: StepWords) = ended { moment.save(step, saved, left) }

        override suspend fun change(step: String, change: StepChange) = ended { moment.change(step, change) }

        override suspend fun delete(steps: Set<String>) = ended { moment.delete(steps) }

        override suspend fun change(change: RoadmapChange) = ended { moment.change(change) }

        override suspend fun add(plan: Plan) = ended { moment.add(plan) }
    }

    private suspend fun <T> ended(write: suspend () -> RoadmapEnd<T>): RoadmapEnd<T> {
        val actual = if (writes) write() else RoadmapEnd.NotWritten
        return if (isKnown) actual else RoadmapEnd.NotKnown
    }
}

internal fun start(backedUp: File, leftOut: File) =
    DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")

internal fun device(backedUp: File, leftOut: File) =
    PhoneDevice({ Device(start(backedUp, leftOut)) }) { throw AssertionError("${it.call} failed") }

internal fun shelf(backedUp: File, leftOut: File) = Unsteady(StoredRoadmap(device(backedUp, leftOut)))

internal fun TemporaryFolder.shelf() = shelf(newFolder("backed_up"), newFolder("left_out"))

internal suspend fun CoroutineScope.look(keeper: RoadmapKeeper) {
    keeper.look()
    untilAtRest()
}

internal suspend fun CoroutineScope.untilAtRest() = coroutineContext.job.children.forEach { it.join() }

internal suspend fun CoroutineScope.keeper(shelf: RoadmapShelf) = RoadmapKeeper(shelf, NobodyShares, this).also { look(it) }

// For the tests in which nobody pastes a link.
internal object NobodyShares : SharedRoadmaps {
    override suspend fun addressed(words: String): RoadmapLink? = null

    override fun seen(roadmap: String) = flowOf(Opening.Gone)

    override fun seenWithProgress(roadmap: String) = flowOf(Opening.Gone)

    override suspend fun fork(roadmap: String, copyId: String) = ForkEnd.Refused

    override suspend fun put(block: Block) = BlockEnd.NotDone

    override suspend fun isBlocked(roadmap: String) = false

    override val reportLetters = 0

    override suspend fun report(report: RoadmapReport) = ReportTrouble.NotTaken
}

internal val RoadmapKeeper.roadmaps: Roadmaps get() = checkNotNull(roadmap).roadmaps

internal suspend fun RoadmapKeeper.open(id: String): OpenRoadmap = (roadmaps.open(id) as Opening.Read).roadmap

internal suspend fun RoadmapKeeper.board(id: String): Board = open(id).board(BoardQuery())

internal suspend fun RoadmapKeeper.plant(title: String, text: String): String {
    val id = checkNotNull(newRoadmapId())
    assertEquals(done, create(NewRoadmap(id, title, readPlan(text, into = null))))
    return id
}

internal suspend fun RoadmapKeeper.newStepId(roadmap: String) = checkNotNull(beginStep(roadmap, named = "", after = null)).step.id

internal suspend fun RoadmapKeeper.idOf(roadmap: String, title: String): String {
    val board = board(roadmap)
    return listOf(board.upNext, board.locked, board.done).flatMap { it.window(0, 50) }.single { it.title == title }.id
}

internal val Steps.titles get() = window(0, 50).map { it.title }

internal val done = Ended.Made(Unit)

internal fun refused(why: Refusal) = Ended.Refused(why)
