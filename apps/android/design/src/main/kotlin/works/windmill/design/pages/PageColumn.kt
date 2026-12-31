package works.windmill.design.pages

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import works.windmill.design.theme.ColumnWidth

// A page over the room: a column no wider than words are read, whose foot is the keyboard while that is up.
@Composable
fun PageColumn(
    bar: @Composable () -> Unit,
    snackbar: @Composable () -> Unit,
    foot: @Composable () -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) {
    PageFrame(
        bar,
        Modifier.wrapContentWidth().widthIn(max = ColumnWidth).imePadding(),
        foot,
        snackbar,
        content = content,
    )
}
