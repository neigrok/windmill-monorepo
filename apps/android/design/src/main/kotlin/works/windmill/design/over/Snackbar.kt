package works.windmill.design.over

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarData
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.key
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import works.windmill.design.R
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// Where a page says what has happened, over its foot, until it passes or a swipe takes it away. What one must act on stands on the page instead.
@Composable
fun SnackbarPlace(said: SnackbarHostState, modifier: Modifier = Modifier) {
    SnackbarHost(said, modifier.widthIn(max = ColumnWidth)) {
        key(it) {
            SwipeToDismissBox(rememberSwipeToDismissBoxState(), backgroundContent = { }, onDismiss = { _ -> it.dismiss() }) {
                PassingLine(it, Modifier.padding(horizontal = Space.side, vertical = Space.close))
            }
        }
    }
}

// One line that passes by itself, with one act at most, or with a cross where it stays until it is closed.
@Composable
fun PassingLine(said: SnackbarData, modifier: Modifier = Modifier) {
    val act: (@Composable () -> Unit)? = said.visuals.actionLabel?.let { { Act(it, said::performAction) } }
    val close: (@Composable () -> Unit)? = if (said.visuals.withDismissAction) ({ Close(said::dismiss) }) else null
    val below = largeText

    Snackbar(
        modifier = modifier,
        action = act ?: close.takeIf { below },
        dismissAction = close.takeUnless { below && act == null },
        actionOnNewLine = below,
        shape = MaterialTheme.shapes.medium,
    ) { Text(said.visuals.message) }
}

@Composable
private fun Act(words: String, onClick: () -> Unit) {
    val colours = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.inversePrimary)

    TextButton(onClick, colors = colours) { Text(words) }
}

@Composable
private fun Close(onClick: () -> Unit) {
    val ink = MaterialTheme.colorScheme.inverseOnSurface

    IconButton(onClick) { Icon(painterResource(R.drawable.close), stringResource(R.string.dismiss), tint = ink) }
}
