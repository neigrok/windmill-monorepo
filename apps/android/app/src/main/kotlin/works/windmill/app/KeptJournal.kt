package works.windmill.app

import android.view.Window
import androidx.compose.runtime.Composable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.JournalPage
import works.windmill.journal.JournalRoom
import works.windmill.shell.StoreShut

// The journal's page over what is kept. Until that is read the room's bar stands alone, and where it cannot be read the
// room says so.
@Composable
fun KeptJournal(journal: JournalKeeper, window: Window, menu: @Composable () -> Unit) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { journal.look() }

    val open = journal.open
    when {
        open != null -> JournalPage(open.writing, open.deletion, open.earlier, window, menu)
        journal.isShut -> WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = journal::look, menu) }
        else -> JournalRoom(menu)
    }
}
