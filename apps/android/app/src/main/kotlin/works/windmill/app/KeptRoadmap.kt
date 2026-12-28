package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.StoreShut

// Roadmap over what is kept. Until that is read there is the bar alone, and where it cannot be read the room says so.
@Composable
fun KeptRoadmap(keeper: RoadmapKeeper, menu: @Composable () -> Unit) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { keeper.look() }

    if (keeper.isShut) {
        WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = keeper::look, menu) }
    } else {
        RoadmapRoom(menu, keeper.roadmap)
    }
}
