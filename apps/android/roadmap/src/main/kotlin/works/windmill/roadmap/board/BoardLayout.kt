package works.windmill.roadmap.board

// How many locked steps stand on the Board itself. The others are a tap away.
private const val NEAREST = 5

// What stands on the Board, from the top down, and where: the head of a group, its rows, and the doors to what is not shown.
// Folded, it is what a person needs now. Whole, it is everything that the query finds.
class BoardLayout(private val drawn: DrawnBoard, isWhole: Boolean, isOwn: Boolean = true) {
    private val upNext = drawn.upNext.count
    private val locked = drawn.locked.count
    private val done = drawn.done.count

    // Nothing is left to do, and there was something.
    val isAllDone = !isWhole && upNext == 0 && locked == 0 && done > 0

    // A reader is told by the bar alone.
    val praises = isAllDone && isOwn

    val showsDone = done > 0 && (isWhole || isAllDone)
    val leadsToDone = done > 0 && !showsDone
    val leadsToLocked = !isWhole && locked > NEAREST

    // A step that has just been made is shown after the nearest, wherever it stands among the rest.
    private val revealed = drawn.query.revealed?.let(drawn.board.locked::place)?.takeIf { leadsToLocked && it >= NEAREST }

    val lockedShown = when {
        !leadsToLocked -> locked
        revealed != null -> NEAREST + 1
        else -> NEAREST
    }

    fun lockedPlace(shown: Int): Int = if (revealed != null && shown == NEAREST) revealed else shown

    // Where the list holds a step, or none where it does not show it.
    fun place(step: String): Int? {
        val board = drawn.board
        val upNextRows = if (upNext > 0) upNext + 1 else 0
        val lockedRows = if (locked > 0) 1 + lockedShown + (if (leadsToLocked) 1 else 0) else 0

        board.upNext.place(step)?.let { return 1 + it }
        board.locked.place(step)?.let { place ->
            val shown = if (place == revealed) NEAREST else place
            return if (shown < lockedShown) upNextRows + 1 + shown else null
        }
        val inDone = board.done.place(step)?.takeIf { showsDone } ?: return null
        return (if (praises) 1 else 0) + upNextRows + lockedRows + 1 + inDone
    }
}
