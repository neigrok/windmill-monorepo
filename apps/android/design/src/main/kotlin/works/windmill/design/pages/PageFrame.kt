package works.windmill.design.pages

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ScaffoldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

// The bar of a page, and all else in the height that it leaves. So a foot never stands over the bar, however tall it grows.
@Composable
fun PageFrame(
    bar: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    foot: @Composable () -> Unit = {},
    snackbar: @Composable () -> Unit = {},
    button: @Composable () -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) {
    Column(modifier) {
        bar()
        Scaffold(
            bottomBar = foot,
            snackbarHost = snackbar,
            floatingActionButton = button,
            contentWindowInsets = ScaffoldDefaults.contentWindowInsets.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom),
            content = content,
        )
    }
}
