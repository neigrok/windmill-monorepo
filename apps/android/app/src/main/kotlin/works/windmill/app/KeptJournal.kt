package works.windmill.app

import android.view.Window
import androidx.compose.runtime.Composable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.JournalPage
import works.windmill.journal.JournalRoom
import works.windmill.journal.LookingBack
import works.windmill.shell.StoreShut

// The journal's page over what is kept. Until that is read the room's bar stands alone, and where it cannot be read the
// room says so. `asksToWrite` is a person who came from outside the app to write tonight.
@Composable
fun KeptJournal(
    journal: JournalKeeper,
    lookingBack: LookingBack,
    window: Window,
    onKeep: () -> Unit,
    asksToWrite: Boolean = false,
    onAsked: () -> Unit = {},
    menu: @Composable () -> Unit,
) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { journal.look() }

    val open = journal.open
    when {
        open != null -> JournalPage(
            open.writing,
            open.deletion,
            open.earlier,
            lookingBack,
            window,
            open.refusedDays,
            onKeep.takeIf { journal.offersKeep },
            asksToWrite,
            onAsked,
            menu,
        )
        journal.isShut -> WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = journal::look, menu) }
        else -> JournalRoom(menu)
    }
}
