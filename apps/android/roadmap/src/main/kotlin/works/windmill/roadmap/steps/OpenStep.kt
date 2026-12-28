package works.windmill.roadmap.steps

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepEdit

// What is written of a step while something of it is shown: it follows the step as each moment has it, and its words are
// kept as the page is left and as the app is. `onGone` is told once the step is not there and nothing is typed on it.
@Composable
fun openStep(roadmap: OpenRoadmap, step: String, work: RoadmapWork, onGone: () -> Unit): StepEdit {
    val edit = remember(roadmap.id, step) { work.edit(roadmap.id, step) }

    LaunchedEffect(edit, roadmap) { edit.follow(roadmap.page(step)) }
    LaunchedEffect(edit.isGone, edit.isChanged) { if (edit.isGone && !edit.isChanged) onGone() }
    LaunchedEffect(edit) { edit.listen() }

    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { edit.keep() }
    DisposableEffect(edit) { onDispose { edit.keep() } }

    return edit
}
