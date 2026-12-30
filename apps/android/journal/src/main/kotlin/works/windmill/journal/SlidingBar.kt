package works.windmill.journal

import androidx.compose.animation.core.animate
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.unit.Velocity

// A bar that leaves as a person reads on and is back as soon as they turn round. Material's own takes the first of every
// scroll for itself, since its page grows into the room it leaves; this one lies over the page and moves beside it.
class SlidingBar : NestedScrollConnection {
    var height by mutableFloatStateOf(0f)

    private var slid by mutableFloatStateOf(0f)

    // How much of it has left, in pixels.
    val away get() = slid.coerceIn(0f, height)

    // A page that is at its top, or too short to scroll, still brings the bar back.
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        val moved = consumed.y + available.y.coerceAtLeast(0f)
        slid = (away - moved).coerceIn(0f, height)

        return Offset.Zero
    }

    // It never rests halfway.
    override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
        animate(initialValue = away, targetValue = if (away > height / 2) height else 0f) { value, _ -> slid = value }

        return Velocity.Zero
    }
}
