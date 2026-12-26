package works.windmill.roadmap

import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import works.windmill.design.bars.TopBar

// The room's bar on its ground, until the Board comes (android.md §12, step 14).
@Composable
fun RoadmapRoom(menu: @Composable () -> Unit) {
    Scaffold(topBar = { TopBar(lead = menu) }) { }
}
