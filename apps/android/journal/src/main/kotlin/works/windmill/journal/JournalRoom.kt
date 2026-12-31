package works.windmill.journal

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import works.windmill.design.bars.TopBar
import works.windmill.design.state.LoadingPage

// The room's bar over a page that loads, until the journal's own comes.
@Composable
fun JournalRoom(menu: @Composable () -> Unit) {
    Scaffold(topBar = { TopBar(lead = menu) }) { inside -> LoadingPage(Modifier.padding(inside)) }
}
