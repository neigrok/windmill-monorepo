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
)

// Stands on each page that shows the list or goes by it, which is read anew there after every change to the roadmaps. No other
// page pays for that.
@Composable
internal fun ListInSight(room: Roadmap) {
    LaunchedEffect(room.roadmaps) { room.work.store.refreshList() }
}
