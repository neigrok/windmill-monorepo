package works.windmill.roadmap.board

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import works.windmill.roadmap.coach.ChatReading
import works.windmill.roadmap.graph.GraphReading
import works.windmill.roadmap.kept.Board
import works.windmill.roadmap.kept.BoardQuery
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.Rows
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.landed.Landings

// How many rows are asked for at once, and how many such windows are held. A list looks up to 130 rows ahead and 100 back
// of what is seen, so with fewer than these it would ask for the same ones over and over.
private const val WINDOW = 50
private const val HELD = 8

// The rows of a long list that are near what is seen. The others are asked for once they come near.
class Windows<T>(private val rows: Rows<T>) {
    val count get() = rows.count

    private val held = object : LinkedHashMap<Int, List<T>>(HELD, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<Int, List<T>>) = size > HELD
    }

    fun row(at: Int): T {
        val window = held.getOrPut(at / WINDOW) { rows.window(at / WINDOW * WINDOW, WINDOW) }
        return window[at % WINDOW]
    }
}

// A Board as it is drawn: what was asked, of which moment, and the rows that have come.
class DrawnBoard(val roadmap: OpenRoadmap, val query: BoardQuery, val board: Board, internal val moment: Any) {
    val upNext = Windows<StepRow>(board.upNext)
    val locked = Windows<StepRow>(board.locked)
    val done = Windows<StepRow>(board.done)
}

// Reads the open roadmap and its Board, each time either has changed.
@Stable
class BoardReading {
    // Whether the roadmap can be read, once that is known.
    var opening by mutableStateOf<Opening?>(null)
        private set

    // The roadmap as it was last read, which stays once it is gone.
    var last: OpenRoadmap? = null
        private set

    val map = GraphReading()
    internal val chat = ChatReading()
    internal val landings = Landings()

    var tries by mutableIntStateOf(0)
        private set

    private var newest by mutableStateOf<DrawnBoard?>(null)
    private var seen: DrawnBoard? = null

    suspend fun read(opened: Opening, query: BoardQuery, moment: Any = opened) {
        opening = opened
        if (opened is Opening.Read) last = opened.roadmap

        newest = when (opened) {
            is Opening.Read -> DrawnBoard(opened.roadmap, query, opened.roadmap.board(query), moment)
            is Opening.OnItsWay, Opening.Unread, Opening.Gone -> null
        }
    }

    fun tryAgain() {
        opening = null
        tries++
    }

    // What is seen now. Another query shows as soon as it is read. A change to the same Board waits while it `stands`,
    // and one that is about to be overtaken by a later moment is never seen.
    fun board(moment: Any?, stands: Boolean): DrawnBoard? {
        val next = newest
        val last = seen
        val isSame = last != null && next != null && last.query == next.query

        if (!isSame || (!stands && next.moment === moment)) seen = next
        return seen
    }
}

// Follows a roadmap and its Board for as long as they are shown, and its Graph once that is.
@Composable
fun BoardReading.Following(roadmaps: Roadmaps, id: String, query: BoardQuery, isGraph: Boolean) {
    LaunchedEffect(this, roadmaps, query, tries) { read(roadmaps.open(id), query, roadmaps) }
    FollowingMap(isGraph)
}

@Composable
internal fun BoardReading.FollowingMap(isGraph: Boolean) {
    val roadmap = (opening as? Opening.Read)?.roadmap
    LaunchedEffect(this, roadmap, isGraph) { if (isGraph && roadmap != null) map.read(roadmap) }
}
