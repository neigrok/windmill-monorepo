package works.windmill.shell

import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar

// What is the person's and belongs to no room. A row comes with the step that gives it something to do.
@Composable
fun YouPage(onBack: () -> Unit) {
    Scaffold(topBar = { TopBar(stringResource(R.string.you), lead = { BackButton(onBack) }) }) { }
}
