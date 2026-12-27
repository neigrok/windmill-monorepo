package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.GymRoom
import works.windmill.shell.StoreShut

// The gym over what is kept. Until that is read its places are empty, and where it cannot be read the room says so.
@Composable
fun KeptGym(keeper: GymKeeper, menu: @Composable () -> Unit) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { keeper.look() }

    if (keeper.isShut) {
        WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = keeper::look, menu) }
    } else {
        GymRoom(menu, keeper.gym)
    }
}
