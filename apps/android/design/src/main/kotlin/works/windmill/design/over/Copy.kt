package works.windmill.design.over

import android.content.ClipData
import android.os.Build
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R

// Copies words, and says so where the page says what has happened. From its version 13 on Android says it by itself.
// Where the clipboard refuses them nothing is said.
@Composable
fun rememberCopy(said: SnackbarHostState): (words: String) -> Unit {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val copied = stringResource(R.string.copied)

    return remember(clipboard, said, copied) {
        { words ->
            scope.launch {
                try {
                    clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words)))
                } catch (_: RuntimeException) {
                    return@launch
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) return@launch

                said.currentSnackbarData?.takeIf { it.visuals.message == copied }?.dismiss()
                said.showSnackbar(copied)
            }
        }
    }
}
