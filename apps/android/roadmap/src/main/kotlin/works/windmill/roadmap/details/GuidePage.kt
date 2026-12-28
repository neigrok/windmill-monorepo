package works.windmill.roadmap.details

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.SectionHead
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.EditedText
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.steps.OpenField

// How near its limit a guide tells what is left, and how many times over it is still taken, for a person to shorten it.
private const val COUNTED_WITHIN = 500
private const val TAKEN_TIMES = 4

// What a person works toward, for whoever reads the roadmap: its own guide, and after it those of the roadmaps above.
@Composable
internal fun GuidePage(roadmap: OpenRoadmap, about: RoadmapAbout, work: RoadmapWork, pages: RoadmapPages, snackbar: @Composable () -> Unit) {
    val draft = pages.open.about?.guide
    if (draft != null) return GuideEditor(draft, roadmap, about, work, pages, snackbar)

    val write = { pages.writeGuide(Typed(about.guide, about.guide)) }
    val title = if (about.above.isEmpty()) R.string.guide else R.string.guides
    RoomPage(
        bar = {
            TopBar(stringResource(title), line = roadmapTitle(roadmap.title), lead = { BackButton(pages::closeAboutPage) }) {
                if (about.guide.isNotBlank()) {
                    Button(stringResource(R.string.edit_guide), write, style = ButtonStyle.Text, size = ButtonSize.Small)
                }
            }
        },
        snackbar = snackbar,
    ) { inside ->
        if (about.guide.isBlank() && about.above.isEmpty()) return@RoomPage Middle(inside) { NoGuide(onAdd = write) }

        SelectionContainer(Modifier.padding(inside)) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = Space.group)) {
                if (about.guide.isBlank()) NoGuide(onAdd = write) else GuideText(about.guide)
                for (guide in about.above) {
                    SectionHead(stringResource(R.string.from_above, roadmapTitle(guide.title)), voice = HeadVoice.Quiet)
                    GuideText(guide.text, isQuiet = true)
                }
            }
        }
    }
}

@Composable
private fun NoGuide(onAdd: () -> Unit) {
    StatePage(Design.drawable.book_2, stringResource(R.string.no_guide_yet), words = stringResource(R.string.working_toward)) {
        Button(stringResource(R.string.add_guide), onAdd)
    }
}

@Composable
private fun GuideText(words: String, isQuiet: Boolean = false) {
    Text(
        words,
        Modifier.padding(horizontal = Space.side),
        color = MaterialTheme.colorScheme.run { if (isQuiet) onSurfaceVariant else onSurface },
        style = MaterialTheme.typography.bodyLarge,
    )
}

// The guide is saved whole by the tick. Until then it lies with the pages, which Android keeps for an app that it ends.
@Composable
private fun GuideEditor(
    draft: Typed,
    roadmap: OpenRoadmap,
    about: RoadmapAbout,
    work: RoadmapWork,
    pages: RoadmapPages,
    snackbar: @Composable () -> Unit,
) {
    val words = remember { EditedText().apply { write(draft) } }
    val focus = remember { FocusRequester() }
    val longest = work.store.limits.guide
    var isSaving by remember { mutableStateOf(false) }
    var asks by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(about.guide) { words.follow(about.guide) }
    LaunchedEffect(Unit) { snapshotFlow { Typed(words.text, words.over) }.collect(pages::writeGuide) }

    val length = words.text.codePointCount(0, words.text.length)
    val isChanged = words.typed != null && (words.text.isNotBlank() || words.over.isNotBlank())
    val leave = { if (isChanged) asks = true else pages.closeGuideDraft() }
    val save = {
        isSaving = true
        work.change(roadmap.id, RoadmapChange.WriteGuide(Typed(words.text, words.over))) { isMade ->
            isSaving = false
            if (isMade) pages.closeGuideDraft()
        }
    }
    BackHandler(onBack = leave)

    RoomPage(
        bar = { TopBar(stringResource(R.string.guide), line = roadmapTitle(roadmap.title)) },
        foot = {
            Foot {
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    IconButton(Design.drawable.close, stringResource(R.string.let_changes_go), leave, style = IconButtonStyle.Neutral)
                    if (length >= longest - COUNTED_WITHIN) Count(longest - length)
                    IconButton(
                        Design.drawable.check,
                        stringResource(R.string.save_words),
                        save,
                        style = IconButtonStyle.Main,
                        enabled = isChanged && length <= longest && !isSaving,
                    )
                }
            }
        },
        snackbar = snackbar,
    ) { inside ->
        Column(Modifier.fillMaxSize().padding(inside).verticalScroll(rememberScrollState())) {
            OpenField(
                words.field,
                stringResource(R.string.working_toward),
                MaterialTheme.typography.bodyLarge,
                longest * TAKEN_TIMES,
                Modifier.padding(horizontal = Space.side).focusRequester(focus),
            )
        }
    }

    if (asks) {
        Dialog(
            title = stringResource(R.string.let_changes_go_question),
            yes = Answer(stringResource(R.string.let_changes_go), destroys = true, act = pages::closeGuideDraft),
            onNo = { asks = false },
            no = stringResource(R.string.leave_it),
        )
    }
}

// What is left, or how much is over, which TalkBack says as soon as it is.
@Composable
private fun Count(left: Int) {
    val isOver = left < 0

    Text(
        if (isOver) counted(R.plurals.characters_over, -left) else counted(R.plurals.characters_left, left),
        Modifier.semantics { if (isOver) liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.run { if (isOver) onSurface else onSurfaceVariant },
        style = MaterialTheme.typography.bodyMedium,
    )
}
