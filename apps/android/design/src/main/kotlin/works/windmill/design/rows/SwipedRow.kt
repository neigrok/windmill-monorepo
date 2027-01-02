package works.windmill.design.rows

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxDefaults
import androidx.compose.material3.SwipeToDismissBoxState
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.launch
import works.windmill.design.R
import works.windmill.design.theme.Space

// A row that a swipe to the left takes away, or asks about first, and then `comesBack`. No swipe is seen or told by
// TalkBack: the row's own menu holds the same act.
@Composable
fun SwipedRow(
    place: RowPlace,
    onAway: () -> Unit,
    modifier: Modifier = Modifier,
    comesBack: Boolean = false,
    row: @Composable () -> Unit,
) {
    val swiped = rememberSwipeToDismissBoxState()
    val scope = rememberCoroutineScope()

    SwipeToDismissBox(
        state = swiped,
        modifier = modifier,
        enableDismissFromStartToEnd = false,
        onDismiss = {
            onAway()
            if (comesBack) scope.launch { swiped.reset() }
        },
        backgroundContent = {
            if (swiped.dismissDirection == SwipeToDismissBoxValue.EndToStart) {
                Under(place, Alignment.CenterEnd, destroys = true, atSides = Space.group) {
                    Icon(painterResource(R.drawable.delete), contentDescription = null)
                }
            }
        },
    ) { row() }
}

// What a swipe does, and what shows from under the row while a finger is down.
class Swipe(val words: String, @DrawableRes val symbol: Int, val destroys: Boolean = false, val act: () -> Unit)

// A row that two swipes act on, one from each side, or one, or none: a finger drawn across it never taps it. It comes back at once, and what the act changes shows on
// the list. TalkBack is told of neither: the row names the same acts itself.
@Composable
fun SwipedRow(
    place: RowPlace,
    fromStart: Swipe?,
    fromEnd: Swipe?,
    modifier: Modifier = Modifier,
    row: @Composable () -> Unit,
) {
    // Not kept with the page: an act that leads to another page leaves the row swiped, and it would act anew on the way back.
    val threshold = SwipeToDismissBoxDefaults.positionalThreshold
    val swiped = remember { SwipeToDismissBoxState(SwipeToDismissBoxValue.Settled, threshold) }
    val scope = rememberCoroutineScope()

    SwipeToDismissBox(
        state = swiped,
        modifier = modifier,
        enableDismissFromStartToEnd = fromStart != null,
        enableDismissFromEndToStart = fromEnd != null,
        onDismiss = { side ->
            when (side) {
                SwipeToDismissBoxValue.StartToEnd -> fromStart?.act?.invoke()
                SwipeToDismissBoxValue.EndToStart -> fromEnd?.act?.invoke()
                SwipeToDismissBoxValue.Settled -> Unit
            }
            scope.launch { swiped.reset() }
        },
        backgroundContent = {
            when (swiped.dismissDirection) {
                SwipeToDismissBoxValue.StartToEnd -> fromStart?.let { Under(it, place, Alignment.CenterStart) }
                SwipeToDismissBoxValue.EndToStart -> fromEnd?.let { Under(it, place, Alignment.CenterEnd) }
                SwipeToDismissBoxValue.Settled -> Unit
            }
        },
    ) { row() }
}

@Composable
private fun Under(swipe: Swipe, place: RowPlace, side: Alignment) {
    Under(place, side, swipe.destroys, atSides = Space.side) {
        Row(Modifier.clearAndSetSemantics {}, Arrangement.spacedBy(Space.close), Alignment.CenterVertically) {
            if (side == Alignment.CenterStart) Icon(painterResource(swipe.symbol), contentDescription = null)
            Text(swipe.words, style = MaterialTheme.typography.labelLarge)
            if (side == Alignment.CenterEnd) Icon(painterResource(swipe.symbol), contentDescription = null)
        }
    }
}

// The ground that a swipe uncovers. Nothing is left free above and below: a low row has just the height for its symbol.
@Composable
private fun Under(place: RowPlace, side: Alignment, destroys: Boolean, atSides: Dp, says: @Composable () -> Unit) {
    val colours = MaterialTheme.colorScheme
    val ground = if (destroys) colours.error else colours.primary
    val ink = if (destroys) colours.onError else colours.onPrimary

    Box(Modifier.fillMaxSize().background(ground, place.shape).padding(horizontal = atSides), side) {
        CompositionLocalProvider(LocalContentColor provides ink, content = says)
    }
}
