package works.windmill.roadmap

import java.time.Clock
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps

// The roadmaps as they stand, and the work on them, which outlives the screen.
class Roadmap(
    val roadmaps: Roadmaps,
    val work: RoadmapWork,
    val doors: RoadmapDoors = RoadmapDoors(),
    val clock: Clock = Clock.systemDefaultZone(),
)

// What the Board leads to and does not hold itself. Until a page is built its door is none, and nothing on the screen leads
// there; a tap on a step then opens its menu.
class RoadmapDoors(
    val onStep: ((roadmap: String, step: String) -> Unit)? = null,
    val onEdit: ((roadmap: String, step: String) -> Unit)? = null,
    // About a step, or about the whole roadmap.
    val onGraph: ((roadmap: String, step: String?) -> Unit)? = null,
    val onCoach: ((roadmap: String, step: String?) -> Unit)? = null,
    val onDetails: ((roadmap: String) -> Unit)? = null,
    val onSetAside: (() -> Unit)? = null,
)
