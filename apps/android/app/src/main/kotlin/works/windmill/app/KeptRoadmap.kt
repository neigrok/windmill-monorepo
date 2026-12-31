package works.windmill.app

import androidx.activity.compose.ReportDrawnWhen
import androidx.compose.runtime.Composable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.app.account.AccountKeeper
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.StoreShut

// Roadmap over what is kept. Until that is read there is the bar alone, and where it cannot be read the room says so.
@Composable
fun KeptRoadmap(
    keeper: RoadmapKeeper,
    account: AccountKeeper,
    menu: @Composable () -> Unit,
    content: @Composable (Roadmap?) -> Unit = { RoadmapRoom(menu, it) },
) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { keeper.look() }
    ReportDrawnWhen { keeper.roadmap != null }

    // Whoever shares a roadmap is shown whether they have to sign in, and a service may say so while they look.
    val room = keeper.roadmap
    if (room?.work?.sharing != null) LookAgain(account)

    if (keeper.isShut) {
        WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = keeper::look, menu) }
    } else {
        content(room)
    }
}
