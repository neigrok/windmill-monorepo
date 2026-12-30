package works.windmill.journal

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import works.windmill.design.acts.Hold
import works.windmill.design.acts.HoldButton
import works.windmill.design.over.LoweredBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuItem

// Where the person stands on their walk, and how long that was before the page whose echoes they follow. A tap on the bar
// opens the sheet with those again, while there are any. Its button leads back to tonight, and held it names every page on
// the way.
@Composable
fun WalkBar(walk: Walk, lookingBack: LookingBack, onTonight: () -> Unit, onStop: (LocalDate) -> Unit) {
    val from = walk.from ?: return
    val here = walk.stops.last()

    val day = here.stamp(namedYear = null)
    var isNaming by remember { mutableStateOf(false) }

    LoweredBar(
        walk.isOn,
        stamp = if (here == from) day else "$day · ${here.before(from)}",
        heard = here.inFull(),
        opens = stringResource(R.string.show_passages),
        onOpen = if (lookingBack.on(from).isEmpty()) null else ({ lookingBack.reopen(from) }),
    ) {
        Box {
            HoldButton(
                stringResource(R.string.back_to_tonight),
                onTonight,
                Hold(stringResource(R.string.open_days)) { isNaming = true },
                Modifier.fillMaxWidth(),
            )

            Menu(isNaming, onDismiss = { isNaming = false }) {
                MenuItem(stringResource(R.string.tonight), { isNaming = false; onTonight() })
                for (stop in walk.stops) {
                    MenuChoice(stop.inFull(), chosen = stop == here, { isNaming = false; onStop(stop) })
                }
            }
        }
    }
}
