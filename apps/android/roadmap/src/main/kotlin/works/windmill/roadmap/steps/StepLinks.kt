package works.windmill.roadmap.steps

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepPage

// The links of a step: those it carries for all who see it, and under them the person's own. A new one is typed in its place
// in the list, as an address alone, and one that stands is renamed there.
@Composable
fun StepLinks(step: ListedStep, roadmap: OpenRoadmap, work: RoadmapWork, onBack: () -> Unit, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val opensLink = linkOpener { work.refuse(Refusal.NothingOpens) }
    var page by retain { mutableStateOf<StepPage?>(null) }

    val words = rememberTextFieldState(step.line)
    var isAdding by rememberSaveable { mutableStateOf(step.line.isNotEmpty()) }
    // The address of the link whose name is being changed.
    var renamed by rememberSaveable { mutableStateOf<String?>(null) }
    var isSaving by remember { mutableStateOf(false) }
    // Whether a new link's line was an address as it was read last.
    var isAddress by remember { mutableStateOf(false) }

    LaunchedEffect(roadmap, step) { step.page(roadmap)?.let { page = it } ?: onBack() }
    LaunchedEffect(isAdding) {
        if (isAdding) snapshotFlow { words.text.toString() }.collectLatest { isAddress = work.store.address(it) != null }
    }

    val standing = page?.links?.find { it.url == renamed }
    val isWriting = isAdding || standing != null
    val end = {
        isAdding = false
        renamed = null
        isAddress = false
        words.clearText()
    }
    val save = {
        if (!isSaving) {
            isSaving = true
            val typed = words.text.toString()
            scope.launch {
                val change = when {
                    standing != null -> StepChange.RetitleLink(standing, typed)
                    else -> work.store.address(typed)?.let { StepChange.AddLink(it.address, title = "") }
                }
                if (change != null) {
                    val refusal = step.changed(change)
                    if (refusal == null) end() else work.refuse(refusal)
                }
                isSaving = false
            }
        }
    }
    BackHandler(isWriting, end)

    val unsaved = words.text.toString().takeIf { it != standing?.title }.orEmpty()
    LaunchedEffect(unsaved) { step.write(unsaved) }

    RoomPage(
        bar = { TopBar(stringResource(R.string.links), lead = { BackButton(if (isWriting) end else onBack) }) },
        foot = { if (isWriting) Foot { EndOfWriting(end, save, isReady = (standing != null || isAddress) && !isSaving) } },
        snackbar = snackbar,
    ) { inside ->
        val shown = page ?: return@RoomPage
        val rename = stringResource(R.string.rename)
        val delete = stringResource(R.string.delete)
        val count = shown.links.size + if (shown.takesLinks) 1 else 0

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(shown.links) { at, link ->
                val place = RowPlace.at(at, count)
                if (link.url == renamed) {
                    LinkField(words, stringResource(R.string.link_title), work.store.limits.linkTitle, KeyboardType.Text, place, save)
                    return@itemsIndexed
                }

                val acts = listOf(
                    LineAct(rename, Design.drawable.edit) {
                        end()
                        words.setTextAndPlaceCursorAtEnd(link.title)
                        renamed = link.url
                    },
                    LineAct(delete, Design.drawable.delete, destroys = true) { step.change(StepChange.DeleteLink(link)) },
                )
                ActedRow(place, acts) { hold -> LinkRow(link, place, onTap = { opensLink(link) }, hold) }
            }
            if (shown.takesLinks) {
                item("new") {
                    val place = RowPlace.at(count - 1, count)
                    if (isAdding) {
                        LinkField(words, stringResource(R.string.new_link), LONGEST_ADDRESS, KeyboardType.Uri, place, save)
                    } else {
                        NewLinkRow(place) {
                            end()
                            isAdding = true
                        }
                    }
                }
            }

            if (shown.beside.links.isNotEmpty()) item { SectionHead(stringResource(R.string.only_you), voice = HeadVoice.Quiet) }
            itemsIndexed(shown.beside.links, key = { _, own -> own.id }) { at, own ->
                val place = RowPlace.at(at, shown.beside.links.size)
                val away = LineAct(delete, Design.drawable.delete, destroys = true) { step.change(StepChange.DeleteOwnLink(own.id)) }
                ActedRow(place, listOf(away)) { hold -> LinkRow(own.link, place, onTap = { opensLink(own.link) }, hold) }
            }
        }
    }
}

@Composable
private fun NewLinkRow(place: RowPlace, onTap: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    ListRow(place, voice = RowVoice.Body, acts = RowActs(onTap), lead = { CardSymbol(Design.drawable.add, quiet) }) {
        Text(stringResource(R.string.new_link), style = MaterialTheme.typography.bodyLarge)
    }
}

// The line of a link while it is written. The keyboard comes with it.
@Composable
private fun LinkField(words: TextFieldState, hint: String, longest: Int, type: KeyboardType, place: RowPlace, onNext: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }

    ListRow(
        place,
        voice = RowVoice.Body,
        lead = { CardSymbol(Design.drawable.link, MaterialTheme.colorScheme.onSurfaceVariant) },
    ) {
        OpenField(
            words,
            hint,
            MaterialTheme.typography.bodyLarge,
            longest,
            Modifier.focusRequester(focus),
            isName = true,
            type = type,
            onNext = KeyboardActionHandler { onNext() },
        )
    }
}
