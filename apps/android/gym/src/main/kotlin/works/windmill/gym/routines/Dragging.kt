package works.windmill.gym.routines

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListItemInfo
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.flow.collectLatest

private val EdgeOfList = 72.dp
private val FastestScroll = 12.dp

// A row held by its handle, over a list whose rows that can be moved are known by their keys. It takes its neighbour's
// place as its middle passes the neighbour's, and near an edge the list moves under it.
@Stable
internal class Dragging(
    private val list: LazyListState,
    private val canPass: (Any) -> Boolean,
    private val onPass: (Any, Any) -> Unit,
    private val onDrop: (Any) -> Unit,
) {
    var held by mutableStateOf<Any?>(null)
        private set

    // How far the finger has come from where the row lies in the list.
    private var distance by mutableFloatStateOf(0f)

    private val row: LazyListItemInfo?
        get() = list.layoutInfo.visibleItemsInfo.find { it.key == held }

    fun distance(key: Any): Float = if (key == held) distance else 0f

    fun begin(key: Any) {
        held = key
        distance = 0f
    }

    fun end() {
        val dropped = held
        held = null
        distance = 0f
        dropped?.let(onDrop)
    }

    fun moveBy(pixels: Float) {
        val row = row ?: return
        distance += pixels

        val middle = row.offset + row.size / 2 + distance
        val passed = list.layoutInfo.visibleItemsInfo.find {
            val itsMiddle = it.offset + it.size / 2
            canPass(it.key) && it.key != held && if (it.offset > row.offset) middle > itsMiddle else middle < itsMiddle
        } ?: return

        // The row will lie where its neighbour did, and stays under the finger.
        distance -= if (passed.offset > row.offset) {
            passed.offset + passed.size - row.size - row.offset
        } else {
            passed.offset - row.offset
        }
        onPass(row.key, passed.key)
    }

    // By how much the list should move now, for the edge that the row is held at.
    fun scroll(edge: Float, fastest: Float): Float {
        val row = row ?: return 0f
        val top = row.offset + distance
        val aboveStart = list.layoutInfo.viewportStartOffset + edge - top
        val pastEnd = top + row.size - (list.layoutInfo.viewportEndOffset - edge)

        return when {
            aboveStart > 0 && list.canScrollBackward -> -fastest * (aboveStart / edge).coerceAtMost(1f)
            pastEnd > 0 && list.canScrollForward -> fastest * (pastEnd / edge).coerceAtMost(1f)
            else -> 0f
        }
    }

    suspend fun scrollBy(pixels: Float) = moveBy(list.scrollBy(pixels))
}

@Composable
internal fun rememberDragging(
    list: LazyListState,
    canPass: (Any) -> Boolean,
    onDrop: (Any) -> Unit = {},
    onPass: (Any, Any) -> Unit,
): Dragging {
    val haptics = LocalHapticFeedback.current
    val passable by rememberUpdatedState(canPass)
    val pass by rememberUpdatedState(onPass)
    val drop by rememberUpdatedState(onDrop)

    return remember(list, haptics) {
        Dragging(
            list,
            canPass = { passable(it) },
            onPass = { held, passed ->
                haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                // Otherwise the list would follow the row that stood first, when that one is passed.
                list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
                pass(held, passed)
            },
            onDrop = { drop(it) },
        )
    }
}

// Moves the list for as long as a row is held near its edge.
@Composable
internal fun ScrollWhileDragging(dragging: Dragging) {
    if (dragging.held == null) return
    val density = LocalDensity.current

    LaunchedEffect(dragging) {
        val edge = with(density) { EdgeOfList.toPx() }
        val fastest = with(density) { FastestScroll.toPx() }

        snapshotFlow { dragging.scroll(edge, fastest) != 0f }.collectLatest { isAtEdge ->
            while (isAtEdge) {
                withFrameNanos { }
                dragging.scrollBy(dragging.scroll(edge, fastest))
            }
        }
    }
}

// On the row: it lies over the others and follows the finger.
internal fun Modifier.dragged(dragging: Dragging, key: Any): Modifier = this
    .zIndex(if (dragging.held == key) 1f else 0f)
    .graphicsLayer { translationY = dragging.distance(key) }

// On the handle, which alone takes hold of the row, so that a finger anywhere else scrolls the page.
@Composable
internal fun Modifier.drags(dragging: Dragging, key: Any): Modifier = draggable(
    state = rememberDraggableState(dragging::moveBy),
    orientation = Orientation.Vertical,
    startDragImmediately = true,
    onDragStarted = { dragging.begin(key) },
    onDragStopped = { dragging.end() },
)
