package works.windmill.shell

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.acts.Button
import works.windmill.design.bars.TopBar
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.ColumnWidth

// What this phone holds could not be opened. It claims no more, since nobody knows yet whether another try will do. In
// a room's place it has the menu of the rooms, and the others stay a tap away.
@Composable
fun StoreShut(onTryAgain: () -> Unit, menu: (@Composable () -> Unit)? = null) {
    Scaffold(topBar = { if (menu != null) TopBar(lead = menu) }) { bars ->
        Box(Modifier.fillMaxSize().padding(bars).consumeWindowInsets(bars), Alignment.Center) {
            StatePage(
                StateSymbol.Unread,
                stringResource(R.string.store_shut),
                Modifier.verticalScroll(rememberScrollState()).widthIn(max = ColumnWidth),
            ) {
                Button(stringResource(works.windmill.design.R.string.try_again), onTryAgain)
            }
        }
    }
}
