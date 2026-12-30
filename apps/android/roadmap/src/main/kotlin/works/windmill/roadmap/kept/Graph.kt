package works.windmill.roadmap.kept

import kotlinx.serialization.Serializable

// Steps drawn as a map. Each goes by its place in the roadmap's order. Whatever is asked while a frame is drawn comes from
// memory.
interface MapPicture {
    // The same object for as long as steps are only ticked off.
    val seats: Seats

    fun state(step: Int): StepState

    fun hue(step: Int): Hue

    fun framing(canvas: GraphCanvas): Framing

    // The steps' names, wrapped in one type. This measures every one that was not measured in it yet.
    suspend fun names(type: NameType): Names
}

// A roadmap as such a map, as it stood at one moment.
interface Graph : MapPicture {
    // The places of the steps that open a roadmap.
    val openings: List<Int>

    fun place(step: String): Int?

    fun steps(places: List<Int>): List<StepRow>
}

// A roadmap before and after a proposal at once: what goes stands there beside what comes.
class ProposedGraph(val map: MapPicture, val marks: Marks)

// What a proposal does to a step or to a link.
enum class Mark { Stays, Comes, Changes, Goes }

// By the places of the steps and of the links between them.
class Marks(val steps: List<Mark>, val links: List<Mark>) {
    val newStep: Int? = steps.indexOf(Mark.Comes).takeIf { it >= 0 }
}

// Where the steps stand, in the units of the map's own world, and how they are linked. All of it is flat, since a frame reads
// it from end to end.
class Seats(
    val across: FloatArray,
    val down: FloatArray,
    // Whether a step follows none, and is drawn larger.
    val crowned: BooleanArray,
    // For each link the step it leaves, the one it leads to, and the point its curve bends towards.
    val from: IntArray,
    val to: IntArray,
    val bendAcross: FloatArray,
    val bendDown: FloatArray,
    // The places of the steps in the order of a walk along the branches.
    val walk: IntArray,
    val bounds: Bounds,
    val disc: Disc,
) {
    val count get() = across.size

    // The box around each link's curve: left, top, right and bottom.
    val boxes = FloatArray(from.size * 4).also { boxes ->
        for (link in from.indices) {
            boxes[link * 4] = minOf(across[from[link]], across[to[link]], bendAcross[link])
            boxes[link * 4 + 1] = minOf(down[from[link]], down[to[link]], bendDown[link])
            boxes[link * 4 + 2] = maxOf(across[from[link]], across[to[link]], bendAcross[link])
            boxes[link * 4 + 3] = maxOf(down[from[link]], down[to[link]], bendDown[link])
        }
    }
}

data class Bounds(val left: Double, val top: Double, val right: Double, val bottom: Double)

// How wide a step's disc is in the world, how wide in dp it is drawn at least, and both of a crowned one.
class Disc(val width: Float, val least: Float, val crownedWidth: Float, val crownedLeast: Float)

// What a map is drawn on, in dp: how large it is, how much of it the bars and the phone's edges cover, and how wide a
// step's disc reads well.
data class GraphCanvas(
    val width: Double,
    val height: Double,
    val left: Double,
    val top: Double,
    val right: Double,
    val bottom: Double,
    val disc: Double,
) {
    // The middle of what is left free.
    val middleAcross get() = (left + width - right) / 2
    val middleDown get() = (top + height - bottom) / 2
}

// What of the world stands in the middle of the free part of a canvas, and how many dp a unit of the world takes.
@Serializable
data class Camera(val across: Double, val down: Double, val zoom: Double)

// The camera that shows the whole roadmap, the zoom at which a step reads well, and those a pinch stops at.
class Framing(val whole: Camera, val readable: Double, val floor: Double, val ceiling: Double)

// How names are drawn: how high a line of them is in dp, how wide one may be, and the ruler that measures them.
class NameType(val line: Double, val widest: Double, val measure: (List<String>) -> DoubleArray)

interface Names {
    // Those that find a place on a canvas, and where. What stood last says which of them stay, and what has come by itself
    // or goes, by the clock of `now` in ms.
    suspend fun place(moment: NamesMoment, now: Long, last: StandingNames?): StandingNames
}

data class NamesMoment(val canvas: GraphCanvas, val camera: Camera, val selected: Int?, val additions: List<Addition>)

// Room that a step's name needs beside it: before its first line, and for a line of its own under the last.
data class Addition(val step: Int, val before: Double, val underWidth: Double, val underHeight: Double)

interface StandingNames {
    val names: List<StandingName>

    // When one of them comes or goes by itself, or none while all of them stay.
    val changesAt: Long?
}

enum class NameSide { Below, Above, Right, Left }

// A name's box on the canvas, in dp, beside its step's disc. One that waits holds its place and is not seen yet.
class StandingName(
    val step: Int,
    val lines: List<String>,
    val side: NameSide,
    val left: Double,
    val top: Double,
    val width: Double,
    val height: Double,
    val waits: Boolean,
)
