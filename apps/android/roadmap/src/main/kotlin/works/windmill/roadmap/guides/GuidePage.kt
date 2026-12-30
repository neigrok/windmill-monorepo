package works.windmill.roadmap.guides

import android.content.ClipData
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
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
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.EditedText
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.steps.EndOfWriting
import works.windmill.roadmap.steps.OpenField

// How near its limit a guide tells what is left, and how many times over it is still taken, for a person to shorten it.
private const val COUNTED_WITHIN = 500
private const val TAKEN_TIMES = 4

// What a person works toward, for whoever reads the roadmap: its own guide, and after it that of its folder and those of the
// roadmaps above. A folder's stands alone.
@Composable
internal fun GuidePage(guide: ShownGuide, longest: Int, snackbar: @Composable () -> Unit) {
    val draft = guide.draft
    if (draft != null) return GuideEditor(draft, guide, longest, snackbar)

    val write = { guide.write(Typed(guide.text, guide.text)) }
    val title = if (guide.above.isEmpty()) R.string.guide else R.string.guides
    RoomPage(
        bar = {
            TopBar(stringResource(title), lead = { BackButton(guide::close) }) {
                if (guide.text.isNotBlank()) IconButton(Design.drawable.edit, stringResource(R.string.edit_guide), write)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        if (guide.text.isBlank() && guide.above.isEmpty()) return@RoomPage Middle(inside) { NoGuide(onAdd = write) }

        SelectionContainer(Modifier.padding(inside)) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = Space.group)) {
                if (guide.text.isBlank()) NoGuide(onAdd = write) else GuideText(guide.text)
                guide.readers?.let { Readers(it) }
                for (above in guide.above) {
                    SectionHead(stringResource(R.string.from_above, roadmapTitle(above.title)), voice = HeadVoice.Quiet)
                    GuideText(above.text, isQuiet = true)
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

// Beneath a guide that is read as beneath one that is written, so that nothing moves between the two.
@Composable
private fun Readers(@StringRes says: Int) {
    Text(
        stringResource(says),
        Modifier.padding(start = Space.side, top = Space.side, end = Space.side),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}

// The guide is saved whole by the tick. Until then it lies with the pages, which Android keeps for an app that it ends.
@Composable
private fun GuideEditor(draft: Typed, guide: ShownGuide, longest: Int, snackbar: @Composable () -> Unit) {
    val words = remember { EditedText().apply { write(draft) } }
    val focus = remember { FocusRequester() }
    var isSaving by remember { mutableStateOf(false) }
    var asks by rememberSaveable { mutableStateOf(false) }
    // What the guide is of may go elsewhere while its words are written.
    val written by rememberUpdatedState(guide)

    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(guide.text) { words.follow(guide.text) }
    LaunchedEffect(Unit) { snapshotFlow { Typed(words.text, words.over) }.collect { written.write(it) } }

    val typed = Typed(words.text, words.over)
    val length = typed.text.codePointCount(0, typed.text.length)
    val leave = { if (typed.isChange) asks = true else guide.closeDraft() }
    val save = {
        isSaving = true
        guide.save(typed) { isMade ->
            isSaving = false
            if (isMade) guide.closeDraft()
        }
    }
    BackHandler(onBack = leave)

    RoomPage(
        bar = { TopBar(stringResource(R.string.guide)) },
        foot = {
            Foot {
                val gone = guide.goneSays
                val copy: (@Composable () -> Unit)? = if (gone == null) null else ({ CopyWords(typed.text) })

                gone?.let { Gone(it) }
                EndOfWriting(leave, save, isReady = typed.isChange && length <= longest && !isSaving, instead = copy) {
                    if (gone == null && length >= longest - COUNTED_WITHIN) Count(longest - length)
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
            guide.readers?.let { Readers(it) }
        }
    }

    if (asks) {
        Dialog(
            title = stringResource(R.string.discard_draft_question),
            yes = Answer(stringResource(R.string.discard_draft), destroys = true, act = guide::closeDraft),
            onNo = { asks = false },
            no = stringResource(Design.string.cancel),
        )
    }
}

// TalkBack says it as soon as it is so.
@Composable
private fun Gone(@StringRes says: Int) {
    Text(
        stringResource(says),
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.onSurface,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun CopyWords(words: String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()

    IconButton(
        Design.drawable.content_copy,
        stringResource(R.string.copy_words),
        onClick = { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words))) } },
        style = IconButtonStyle.Main,
    )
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
