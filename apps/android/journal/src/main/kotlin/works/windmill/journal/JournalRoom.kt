package works.windmill.journal

import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import works.windmill.design.bars.TopBar

// The room's bar on its ground, until its page comes (android.md §12, step 9).
@Composable
fun JournalRoom(menu: @Composable () -> Unit) {
    Scaffold(topBar = { TopBar(lead = menu) }) { }
}
