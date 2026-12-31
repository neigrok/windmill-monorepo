package works.windmill.roadmap.landed

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapWork

// What a person is told of the steps of one roadmap that a sync has landed, for as long as it stands open: once in its foot or on
// the step's page, wherever they meet it first. The page goes on saying it.
@Stable
class Landings {
    private var told by mutableStateOf(emptyList<LandedStep>())

    // What the foot tells now.
    var inFoot by mutableStateOf<LandedStep?>(null)
        private set

    fun next(landed: List<LandedStep>) = landed.find { it !in told }

    fun ofStep(step: String, landed: List<LandedStep>) = (told + landed).distinct().filter { it.step == step }

    fun tellInFoot(landed: LandedStep, roadmap: OpenRoadmap, work: RoadmapWork) {
        inFoot = landed
        tell(landed, roadmap, work)
    }

    fun leaveFoot() {
        inFoot = null
    }

    // Whoever has been told is not told again, not even once the app was closed.
    fun tell(landed: LandedStep, roadmap: OpenRoadmap, work: RoadmapWork) {
        if (landed in told) return

        told += landed
        work.clearLanded(roadmap.id, landed)
    }
}
