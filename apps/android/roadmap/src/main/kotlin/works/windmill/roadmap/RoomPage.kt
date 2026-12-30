package works.windmill.roadmap

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import kotlinx.coroutines.launch
import works.windmill.design.theme.ColumnWidth

// A page of the room: a column no wider than words are read, whose foot rides on the keyboard while that is up.
@Composable
internal fun RoomPage(
    bar: @Composable () -> Unit,
    foot: @Composable () -> Unit = {},
    snackbar: @Composable () -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) {
    Scaffold(
        modifier = Modifier.wrapContentWidth().widthIn(max = ColumnWidth).imePadding(),
        topBar = bar,
        bottomBar = foot,
        snackbarHost = snackbar,
        content = content,
    )
}

// Why something was not done, over the foot. A second one takes the place of the first, and does not wait for it to pass.
@Composable
internal fun rememberTelling(snacks: SnackbarHostState): (words: String) -> Unit {
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current

    return { words ->
        haptics.performHapticFeedback(HapticFeedbackType.Reject)
        snacks.currentSnackbarData?.dismiss()
        scope.launch { snacks.showSnackbar(words, duration = SnackbarDuration.Long) }
    }
}
