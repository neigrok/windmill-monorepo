package works.windmill.roadmap.graph

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.OpenRoadmap

// A Graph as it is drawn, or none where the steps cannot be seated.
class DrawnGraph(val roadmap: OpenRoadmap, val graph: Graph?)

// Reads the open roadmap as a map, each time it has changed. The last one lends the next its seats, so it stays when the
// Board is looked at meanwhile.
@Stable
class GraphReading {
    var drawn by mutableStateOf<DrawnGraph?>(null)
        private set

    suspend fun read(roadmap: OpenRoadmap) {
        drawn = DrawnGraph(roadmap, roadmap.graph(earlier = drawn?.graph))
    }
}
