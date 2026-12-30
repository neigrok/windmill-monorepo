package works.windmill.design.over

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R

// Copies words, and says so where the page says what has happened. From its version 13 on Android says it by itself.
@Composable
fun rememberCopy(said: SnackbarHostState): (words: String) -> Unit {
    val copied = stringResource(R.string.copied)

    return rememberCopy {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) return@rememberCopy

        said.currentSnackbarData?.takeIf { it.visuals.message == copied }?.dismiss()
        said.showSnackbar(copied)
    }
}

// Copies words, and has the page show it in its own way. Where the clipboard refuses them nothing is said.
@Composable
fun rememberCopy(onCopied: suspend () -> Unit): (words: String) -> Unit {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val done by rememberUpdatedState(onCopied)

    return remember(clipboard) {
        { words ->
            scope.launch {
                try {
                    clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words)))
                } catch (_: RuntimeException) {
                    return@launch
                }
                done()
            }
        }
    }
}

// To another app, by the phone's own sheet of them. It shows what the link leads to, where that may be told.
fun Context.handOn(link: String, title: String? = null) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_TEXT, link)
    title?.let { send.putExtra(Intent.EXTRA_TITLE, it) }

    startActivity(Intent.createChooser(send, null))
}
