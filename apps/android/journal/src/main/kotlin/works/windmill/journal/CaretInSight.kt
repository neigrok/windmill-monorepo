package works.windmill.journal

import android.view.ViewTreeObserver
import androidx.compose.foundation.lazy.LazyListState

// Keeps the line being written above the keyboard. It looks once the frame is laid out and before it is drawn, so the
// line and the keyboard move in one frame. A finger that scrolls the page away is left alone: only a letter, a caret set
// elsewhere or a foot that moved brings the line back. Whoever reads at the foot of the page stays there when something
// is said under it. `room` is where the line may stand, in the window.
class CaretInSight(
    private val field: PageField,
    private val list: LazyListState,
    private val room: () -> ClosedFloatingPointRange<Float>?,
) : ViewTreeObserver.OnPreDrawListener {
    private var seen: Pair<Int, Float>? = null
    private var atFoot = false

    override fun onPreDraw(): Boolean {
        val room = room() ?: return true
        val now = field.changes to room.endInclusive
        val risen = (seen?.second ?: room.endInclusive) - room.endInclusive
        val wasAtFoot = atFoot
        atFoot = !list.canScrollForward
        if (now == seen) return true

        seen = now
        if (!field.isWritten) {
            if (wasAtFoot && risen > 0) atFoot = list.dispatchRawDelta(risen) == risen
            return true
        }

        val line = field.caretLine() ?: return true
        val below = line.endInclusive - room.endInclusive
        val above = line.start - room.start
        when {
            below > 0 -> list.dispatchRawDelta(below)
            above < 0 -> list.dispatchRawDelta(above)
        }

        return true
    }
}
