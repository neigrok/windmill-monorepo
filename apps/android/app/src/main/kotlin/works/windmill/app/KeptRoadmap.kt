package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import works.windmill.app.account.AccountKeeper
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.StoreShut

// Roadmap over what is kept. Until that is read there is the bar alone, and where it cannot be read the room says so.
@Composable
fun KeptRoadmap(keeper: RoadmapKeeper, account: AccountKeeper, menu: @Composable () -> Unit) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { keeper.look() }

    // Whoever shares a roadmap is shown whether they have to sign in, and a service may say so while they look.
    val room = keeper.roadmap
    val isSharing = room?.work?.sharing != null
    LaunchedEffect(isSharing) {
        while (isSharing) {
            account.look()
            delay(1.seconds)
        }
    }

    if (keeper.isShut) {
        WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = keeper::look, menu) }
    } else {
        RoadmapRoom(menu, room)
    }
}
