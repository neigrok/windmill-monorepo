package works.windmill.design.over

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.bars.CloseButton
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// Rises from the foot over its page, as high as what it holds. A drag down, a tap beside it and the system's Back ask
// `mayClose` first, and close it where nothing speaks against that. One that waits for its answer cannot be put away: it
// has no handle, and Back leaves what lies under it by `onLeave`. A sheet without gestures is still hidden by a tap beside
// it, so this one refuses that too.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BottomSheet(
    isOpen: Boolean,
    onClose: () -> Unit,
    mayClose: () -> Boolean = { true },
    onLeave: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val open by rememberUpdatedState(isOpen)
    val may by rememberUpdatedState(mayClose)
    val waits by rememberUpdatedState(onLeave != null)
    val state = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { it != SheetValue.Hidden || !open || (!waits && may()) },
    )

    // Material raises a sheet as it comes, but not one that is opened again while it goes down.
    LaunchedEffect(isOpen) { if (!isOpen) state.hide() else if (state.hasExpandedState) state.show() }
    if (!isOpen && !state.isVisible) return

    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = state,
        sheetMaxWidth = ColumnWidth,
        shape = sheetShape,
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
        contentColor = MaterialTheme.colorScheme.onSurface,
        scrimColor = MaterialTheme.colorScheme.scrim,
        dragHandle = if (onLeave == null) ({ Handle() }) else null,
        sheetGesturesEnabled = onLeave == null,
    ) {
        BackHandler(enabled = onLeave != null) { onLeave?.invoke() }
        content()
    }
}

// Round where it rises into the page, and square where it stands on the window's edge.
val sheetShape
    @Composable @ReadOnlyComposable get() = MaterialTheme.shapes.large.copy(bottomStart = CornerSize(0.dp), bottomEnd = CornerSize(0.dp))

@Composable
fun Handle() {
    Box(
        Modifier
            .padding(top = Space.line, bottom = Space.hair)
            .size(32.dp, 4.dp)
            .background(MaterialTheme.colorScheme.outline, CircleShape),
    )
}

// What a sheet is.
@Composable
fun SheetHead(title: String) {
    Text(
        title,
        Modifier
            .fillMaxWidth()
            .padding(start = Space.group, top = Space.line, end = Space.group, bottom = Space.close)
            .semantics { heading() },
        style = MaterialTheme.typography.titleLargeEmphasized,
    )
}

// What a form is, between its cross and its one verb, with a second line for what it is about.
@Composable
fun FormHead(title: String, onClose: () -> Unit, line: String? = null, verb: @Composable () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .padding(Space.hair),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CloseButton(onClose)

        Column(
            Modifier
                .weight(1f)
                .padding(start = Space.hair, end = Space.close)
                .semantics(mergeDescendants = true) { heading() },
        ) {
            Text(title, style = MaterialTheme.typography.titleLarge)
            line?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall) }
        }

        verb()
    }
}
