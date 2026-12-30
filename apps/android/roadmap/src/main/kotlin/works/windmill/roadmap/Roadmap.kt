package works.windmill.roadmap

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import java.time.Clock
import works.windmill.roadmap.coach.Coach
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps

// The roadmaps as they stand, and the work on them, which outlives the screen.
class Roadmap(
    val roadmaps: Roadmaps,
    val work: RoadmapWork,
    // Where there is none, nothing on the screen leads to Coach.
    val coach: Coach? = null,
    val clock: Clock = Clock.systemDefaultZone(),
    val sharing: SharingSeat = SharingSeat(),
)

// What only an account and the network can give sharing.
class SharingSeat(
    val isSignedIn: Boolean = false,
    val isOffline: Boolean = false,
    // A sign-in lies over the room, or a question that it ends with.
    val isCovered: Boolean = false,
    val onSignIn: (SharingWish) -> Unit = {},
)

// What a person needs an account for.
enum class SharingWish { Share, Fork, Open, Block }

// Stands on each page that shows the list or goes by it, which is read anew there after every change to the roadmaps. No other
// page pays for that.
@Composable
internal fun ListInSight(room: Roadmap) {
    LaunchedEffect(room.roadmaps) { room.work.store.refreshList() }
}
