package works.windmill.design.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp

private val Joint = RoundedCornerShape(6.dp)
private val Field = RoundedCornerShape(12.dp)
private val Card = RoundedCornerShape(16.dp)

// Three corners, and what is round. Material's scale has eight, and a stock control may ask for any of them.
internal val WindmillShapes = Shapes(
    extraSmall = Joint,
    small = Joint,
    medium = Field,
    large = Card,
    largeIncreased = Card,
    extraLarge = Card,
    extraLargeIncreased = Card,
    extraExtraLarge = Card,
)

object Space {
    // Within a part: a name and its arrow.
    val hair = 4.dp

    // Between neighbours: two buttons, a mark and its word.
    val close = 8.dp

    // The foot over the gesture bar; a mark and a line of words.
    val line = 12.dp

    // A screen's sides, and the inside of a card.
    val side = 16.dp

    // Between groups, and the inside of a dialog.
    val group = 24.dp

    // Before a new part of a page.
    val part = 32.dp
}

// The widest a page grows: 560 dp of words and its two sides.
val ColumnWidth = 592.dp

// Whether a room's places stand at its side and not at its foot. A phone on its side is wide enough, but too low.
val wideWindow: Boolean
    @Composable @ReadOnlyComposable get() {
        val window = LocalWindowInfo.current.containerDpSize
        return window.width >= 600.dp && window.height >= 480.dp
    }

// Whether a phone lies on its side: wide enough for two panes, and too low for one over the other.
val onItsSide: Boolean
    @Composable @ReadOnlyComposable get() {
        val window = LocalWindowInfo.current.containerDpSize
        return window.width >= 600.dp && window.height < 480.dp
    }

// What a control rests at while it cannot be used, its ground and its words alike.
const val RESTING = 0.38f

// A tablet is no phone, and what names or draws one says so.
val isTablet: Boolean
    @Composable @ReadOnlyComposable get() = LocalConfiguration.current.smallestScreenWidthDp >= 600
