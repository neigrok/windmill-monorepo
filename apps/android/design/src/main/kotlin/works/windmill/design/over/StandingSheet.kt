package works.windmill.design.over

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SheetState
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import works.windmill.design.R
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import androidx.compose.material3.BottomSheet as MaterialSheet

enum class SheetHeight { Down, Half, Full }

// Rises from the foot of a page that stays in use above it: at half of the window the page is read and scrolled on, and
// it falls into shade only as the sheet rises to full. A drag, the handle and the system's Back take the sheet a height
// up or down, a tap on the shade closes it, and `onHeight` tells where it comes to rest, where that is not the `height`
// it was given. It stands over everything else of its page, so it comes last in a box with it.
//
// Where half of the window is too low to read in, on a phone on its side or with large text, it stands at full or not at
// all. Its content is as high as what is seen of it, so what stands at the foot of that is in reach at either height.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StandingSheet(
    name: String,
    height: SheetHeight,
    onHeight: (SheetHeight) -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) = Box(Modifier.fillMaxSize()) {
    val room = sheetRoom
    val state = key(room.hasHalf) {
        rememberBottomSheetState(initialValue = room.value(height), enabledValues = room.values)
    }
    val given by rememberUpdatedState(height)
    val rested by rememberUpdatedState(onHeight)

    // On its way the sheet passes other heights, and rests at none of them.
    LaunchedEffect(state) {
        snapshotFlow { state.currentValue.takeIf { !state.isAnimationRunning && it == state.targetValue } }
            .filterNotNull()
            .map(room::height)
            .collect { if (it != given) rested(it) }
    }

    if (height == SheetHeight.Down && !state.isVisible) return@Box

    // Material knows the heights once it has laid the sheet out.
    if (state.hasExpandedState) {
        LaunchedEffect(state, height) {
            when (room.value(height)) {
                SheetValue.Hidden -> state.hide()
                SheetValue.PartiallyExpanded -> state.partialExpand()
                SheetValue.Expanded -> state.expand()
            }
        }
    }

    Shade(state, room, onTap = { onHeight(SheetHeight.Down) })
    MaterialSheet(
        modifier = Modifier.align(Alignment.TopCenter).semantics { paneTitle = name },
        state = state,
        maxWidth = ColumnWidth,
        shape = sheetShape,
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        contentColor = MaterialTheme.colorScheme.onSurface,
        dragHandle = { Handle() },
        contentWindowInsets = { WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom) },
    ) {
        Column(Modifier.asHighAsSeen(state, room), content = content)
    }
}

// How much of its window a standing sheet covers at half, and nothing where it has no half.
val halfSheet: Dp
    @Composable get() = sheetRoom.run { if (hasHalf) lowest else 0.dp }

// What is left of a standing sheet at the foot of its page while one walks through the page. It looks like the sheet
// itself let down that far, and stands under it: the sheet uncovers it as it goes down, and covers it again when a tap or
// a drag upwards on the bar opens the sheet. `stamp` says where one is, and `heard` says it to TalkBack; `opens` is what a
// tap does, where there is a sheet to open. The button leads back.
@Composable
fun LoweredBar(
    isThere: Boolean,
    stamp: String,
    heard: String,
    opens: String,
    onOpen: (() -> Unit)?,
    button: @Composable () -> Unit,
) {
    val open by rememberUpdatedState(onOpen)
    val way = Modifier
        .draggable(rememberDraggableState { if (it < 0) open?.invoke() }, Orientation.Vertical)
        .clickable(interactionSource = null, indication = null, onClickLabel = opens) { open?.invoke() }

    AnimatedVisibility(isThere, enter = EnterTransition.None, exit = slideOutVertically { it }) {
        Box(Modifier.fillMaxWidth(), Alignment.BottomCenter) {
            Column(
                Modifier
                    .widthIn(max = ColumnWidth)
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceContainerLow, sheetShape)
                    .then(if (onOpen == null) Modifier else way)
                    .navigationBarsPadding()
                    .padding(start = Space.side, end = Space.side, bottom = Space.line),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Handle()
                Text(
                    stamp,
                    Modifier.padding(top = Space.close, bottom = Space.line).semantics { contentDescription = heard },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.labelMedium,
                )
                button()
            }
        }
    }
}

// What a window leaves a sheet to rise in: at full it ends at `top`, and it can stand at half where thirteen lines of a
// page find room there.
@OptIn(ExperimentalMaterial3Api::class)
private class SheetRoom(window: Dp, val top: Dp, textScale: Float) {
    val hasHalf = window / 2 >= 312.dp * textScale
    val lowest = if (hasHalf) window / 2 else top
    val unshaded = if (hasHalf) lowest else window
    val values = if (hasHalf) SheetValue.entries.toSet() else setOf(SheetValue.Hidden, SheetValue.Expanded)

    fun value(height: SheetHeight) = when (height) {
        SheetHeight.Down -> SheetValue.Hidden
        SheetHeight.Half -> if (hasHalf) SheetValue.PartiallyExpanded else SheetValue.Expanded
        SheetHeight.Full -> SheetValue.Expanded
    }

    fun height(value: SheetValue) = when (value) {
        SheetValue.Hidden -> SheetHeight.Down
        SheetValue.PartiallyExpanded -> SheetHeight.Half
        SheetValue.Expanded -> SheetHeight.Full
    }
}

private val sheetRoom: SheetRoom
    @Composable get() = SheetRoom(
        window = LocalWindowInfo.current.containerDpSize.height,
        top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 20.dp,
        textScale = LocalDensity.current.fontScale,
    )

// Falls over the page as the sheet rises over what it leaves in use, and takes the taps of a page that is in the dark.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Shade(state: SheetState, room: SheetRoom, onTap: () -> Unit) {
    val colour = MaterialTheme.colorScheme.scrim
    val close = stringResource(R.string.close)
    val taps = Modifier
        .clickable(interactionSource = null, indication = null, onClick = onTap)
        .semantics { contentDescription = close }

    Canvas(Modifier.fillMaxSize().then(if (state.targetValue == SheetValue.Expanded) taps else Modifier)) {
        if (!state.hasExpandedState) return@Canvas

        val risen = (room.unshaded.toPx() - state.requireOffset()) / (room.unshaded - room.top).toPx()
        drawRect(colour, alpha = risen.coerceIn(0f, 1f))
    }
}

// Material lays a sheet out as high as it can rise, and pushes the rest of it out of the window. Once it goes down for
// good, what it holds keeps the height it had.
@OptIn(ExperimentalMaterial3Api::class)
private fun Modifier.asHighAsSeen(state: SheetState, room: SheetRoom) = layout { measurable, constraints ->
    val top = room.top.toPx()
    val offset = if (state.hasExpandedState) state.requireOffset().coerceIn(top, room.lowest.toPx()) else top
    val seen = (constraints.maxHeight - offset).toInt().coerceAtLeast(0)
    val held = measurable.measure(constraints.copy(minHeight = 0, maxHeight = seen))

    layout(held.width, (constraints.maxHeight - top).toInt().coerceAtLeast(0)) { held.place(0, 0) }
}
