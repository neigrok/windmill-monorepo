package works.windmill.roadmap.cover

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Space
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.stepTitle
import works.windmill.roadmap.steps.DESCRIPTION_LINES
import works.windmill.roadmap.steps.FoldedText
import works.windmill.roadmap.steps.LinkRow
import works.windmill.roadmap.steps.OpenedRoadmapRow
import works.windmill.roadmap.steps.linkOpener
import works.windmill.roadmap.steps.rememberFolds
import works.windmill.roadmap.steps.standing

// A step of somebody else's roadmap: what everyone reads of it, and none of what its owner keeps beside it.
@Composable
internal fun ReadStepPage(
    step: String,
    roadmap: OpenRoadmap,
    acts: StepActs,
    pages: RoadmapPages,
    onNothingOpens: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    var page by remember { mutableStateOf<StepPage?>(null) }
    LaunchedEffect(roadmap, step) { roadmap.page(step)?.let { page = it } ?: pages.forgetStep(step) }

    val scroll = rememberLazyListState()
    val isNameAway by remember { derivedStateOf { scroll.firstVisibleItemIndex > 0 } }
    val name = page?.let { stepTitle(it.step.row.title) }

    RoomPage(
        bar = { TopBar(name?.takeIf { isNameAway }, lead = { BackButton(pages::leaveStep) }) },
        foot = { acts.door?.let { Foot { it.Wide(step) } } },
        snackbar = snackbar,
    ) { inside ->
        val folds = rememberFolds()
        var isOpen by rememberSaveable { mutableStateOf(false) }
        val opensLink = linkOpener(onNothingOpens)
        val read = page ?: return@RoomPage

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(start = Space.side, end = Space.side, bottom = Space.group),
        ) {
            item("name") {
                Text(
                    name.orEmpty(),
                    Modifier.padding(horizontal = Space.side).semantics { heading() },
                    color = MaterialTheme.colorScheme.onSurface,
                    style = MaterialTheme.typography.headlineLarge,
                )
            }
            standing(read, folds, acts)

            if (read.description.isNotBlank()) {
                item("description") {
                    FoldedText(
                        AnnotatedString(read.description),
                        lines = if (isOpen) null else DESCRIPTION_LINES,
                        onOpen = { isOpen = true },
                        Modifier.fillMaxWidth().padding(horizontal = Space.side, vertical = Space.line),
                    )
                }
            }
            items(read.links.filter { it.opens != null }) { link -> LinkRow(link, RowPlace.Bare, onTap = { opensLink(link) }) }
            read.step.row.opens?.let { opened -> item("roadmap") { OpenedRoadmapRow(opened, read, roadmap.title) } }
        }
    }
}
