package works.windmill.roadmap

import android.content.ClipData
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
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

// Copies the words that stand beside it.
@Composable
internal fun CopyWords(words: String, style: IconButtonStyle) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()

    IconButton(
        Design.drawable.content_copy,
        stringResource(R.string.copy_words),
        onClick = { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words))) } },
        style = style,
    )
}
