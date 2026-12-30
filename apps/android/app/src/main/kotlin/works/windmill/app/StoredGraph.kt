package works.windmill.app

import java.nio.ByteBuffer
import java.nio.ByteOrder
import works.windmill.core.GraphCamera
import works.windmill.core.GraphCanvas as StoredCanvas
import works.windmill.core.GraphMoment
import works.windmill.core.GraphSeats
import works.windmill.core.HeldGraph
import works.windmill.core.HeldNames
import works.windmill.core.HeldPicture
import works.windmill.core.NameAddition
import works.windmill.core.NameSide as StoredSide
import works.windmill.core.NameSize
import works.windmill.core.PlacedName
import works.windmill.core.PlacedNames
import works.windmill.core.ReviewGraph
import works.windmill.core.RoadmapHue
import works.windmill.roadmap.kept.Addition
import works.windmill.roadmap.kept.Bounds
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Disc
import works.windmill.roadmap.kept.Framing
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.GraphCanvas
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.MapPicture
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.NameSide
import works.windmill.roadmap.kept.NameType
import works.windmill.roadmap.kept.Names
import works.windmill.roadmap.kept.NamesMoment
import works.windmill.roadmap.kept.ProposedGraph
import works.windmill.roadmap.kept.Seats
import works.windmill.roadmap.kept.StandingName
import works.windmill.roadmap.kept.StandingNames
import works.windmill.roadmap.kept.StepState

// A roadmap's map that the library keeps.
internal class StoredGraph(
    val held: HeldGraph,
    private val kinds: Map<Hue, Kind>,
    private val map: StoredMap,
) : Graph, MapPicture by map {
    constructor(held: HeldGraph, kinds: Map<Hue, Kind>, lane: PhoneDevice.Lane, earlier: StoredGraph?) :
        this(held, kinds, StoredMap(held.picture(), lane, earlier?.map))

    override val openings = held.openings().map(UInt::toInt)

    override fun place(step: String) = held.place(step)?.toInt()

    override fun steps(places: List<Int>) = held.steps(places.map(Int::toUInt)).map { shownRow(it, kinds) }
}

// What is drawn of a map is read once, and lent on by the one before it while it holds.
internal class StoredMap(private val held: HeldPicture, private val lane: PhoneDevice.Lane, earlier: StoredMap?) : MapPicture {
    override val seats: Seats = earlier?.takeIf { held.isSeatedAs(it.held) }?.seats ?: shownSeats(held.seats())
    private val states = held.states()
    private val hues = held.hues()

    // The names as they were wrapped last, and in which type.
    @Volatile private var wrapped: Wrapped? = earlier?.wrapped

    private class Wrapped(val type: NameType, val names: HeldNames)

    override fun state(step: Int): StepState = StepStates[states[step].toInt()]

    override fun hue(step: Int): Hue = Hues[hues[step].toInt()]

    override fun framing(canvas: GraphCanvas): Framing {
        val framing = held.framing(storedCanvas(canvas))
        val whole = framing.fit
        val zoom = whole.zoom

        return Framing(
            Camera(
                whole.x + (canvas.middleAcross - canvas.width / 2) / zoom,
                whole.y + (canvas.middleDown - canvas.height / 2) / zoom,
                zoom,
            ),
            framing.readable,
            framing.floor,
            framing.ceiling,
        )
    }

    override suspend fun names(type: NameType): Names {
        val names = lane.ask {
            var wrapping = held.wrapNames(NameSize(type.line, type.widest), wrapped?.takeIf { it.type === type }?.names)
            while (wrapping.names() == null) {
                wrapping = checkNotNull(wrapping.told(type.measure(wrapping.asked()).asList())) { "a width for each name" }
            }
            checkNotNull(wrapping.names())
        }
        wrapped = Wrapped(type, names)

        return StoredNames(names)
    }

    private inner class StoredNames(private val names: HeldNames) : Names {
        override suspend fun place(moment: NamesMoment, now: Long, last: StandingNames?): StandingNames {
            val asked = GraphMoment(
                storedCanvas(moment.canvas),
                storedCamera(moment.camera, moment.canvas),
                now.toULong(),
                moment.selected?.toUInt(),
                moment.additions.map(::storedAddition),
            )

            return lane.ask { StoredStanding(held.placeNames(names, asked, (last as StoredStanding?)?.held)) }
        }
    }

    private companion object {
        // As the library numbers them.
        val StepStates = listOf(StepState.Locked, StepState.UpNext, StepState.Done)
        val Hues = RoadmapHue.entries.map(::shownHue)
    }
}

// The library's numbers for what a proposal does.
internal fun shownGraph(held: ReviewGraph, lane: PhoneDevice.Lane): ProposedGraph {
    val marks = listOf(Mark.Stays, Mark.Comes, Mark.Changes, Mark.Goes)

    return ProposedGraph(
        StoredMap(held.picture, lane, earlier = null),
        held.steps.map { marks[it.toInt()] },
        held.links.map { marks[it.toInt()] },
    )
}

private class StoredStanding(val held: PlacedNames) : StandingNames {
    override val names = held.names().map(::shownName)
    override val changesAt = held.changesAt()?.toLong()
}

// The library puts a point of the world in the middle of the canvas, and the room in the middle of what is free of it.
private fun storedCamera(camera: Camera, canvas: GraphCanvas) = GraphCamera(
    camera.across - (canvas.middleAcross - canvas.width / 2) / camera.zoom,
    camera.down - (canvas.middleDown - canvas.height / 2) / camera.zoom,
    camera.zoom,
)

private fun storedCanvas(canvas: GraphCanvas) =
    StoredCanvas(canvas.width, canvas.height, canvas.top, canvas.right, canvas.bottom, canvas.left, canvas.disc)

private fun storedAddition(addition: Addition) =
    NameAddition(addition.step.toUInt(), addition.before, addition.underWidth, addition.underHeight)

private fun shownName(held: PlacedName) = StandingName(
    held.step.toInt(),
    held.lines,
    when (held.side) {
        StoredSide.BELOW -> NameSide.Below
        StoredSide.ABOVE -> NameSide.Above
        StoredSide.RIGHT -> NameSide.Right
        StoredSide.LEFT -> NameSide.Left
    },
    held.left,
    held.top,
    held.width,
    held.height,
    held.waits,
)

private fun shownSeats(held: GraphSeats): Seats {
    val seats = doubles(held.seats)
    val bends = doubles(held.bends)
    val links = ints(held.links)
    val disc = held.disc
    val crownedWidth = (disc.width * disc.crownedScale).toFloat()

    return Seats(
        across = FloatArray(seats.size / 2) { seats[it * 2].toFloat() },
        down = FloatArray(seats.size / 2) { seats[it * 2 + 1].toFloat() },
        crowned = BooleanArray(held.crowned.size) { held.crowned[it] == 1.toByte() },
        from = IntArray(links.size / 2) { links[it * 2] },
        to = IntArray(links.size / 2) { links[it * 2 + 1] },
        bendAcross = FloatArray(bends.size / 2) { bends[it * 2].toFloat() },
        bendDown = FloatArray(bends.size / 2) { bends[it * 2 + 1].toFloat() },
        walk = ints(held.walk),
        bounds = Bounds(held.bounds.left, held.bounds.top, held.bounds.right, held.bounds.bottom),
        disc = Disc(disc.width.toFloat(), disc.least.toFloat(), crownedWidth, disc.crownedLeast.toFloat()),
    )
}

private fun doubles(bytes: ByteArray) =
    DoubleArray(bytes.size / Double.SIZE_BYTES).also { ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asDoubleBuffer().get(it) }

private fun ints(bytes: ByteArray) =
    IntArray(bytes.size / Int.SIZE_BYTES).also { ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asIntBuffer().get(it) }
