package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.maxLength
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapStore
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepLink
import works.windmill.roadmap.kept.StepPage

// The links of a step: those it carries for all who see it, and under them the person's own.
@Composable
fun StepLinks(step: String, roadmap: OpenRoadmap, work: RoadmapWork, onBack: () -> Unit, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    val opensLink = linkOpener(work)
    var page by remember { mutableStateOf<StepPage?>(null) }
    var isAdding by rememberSaveable { mutableStateOf(false) }
    // The address of the link whose name is being changed.
    var renamed by rememberSaveable { mutableStateOf<String?>(null) }

    LaunchedEffect(roadmap) { roadmap.page(step)?.let { page = it } ?: onBack() }

    RoomPage(
        bar = { TopBar(stringResource(R.string.links), lead = { BackButton(onBack) }) },
        foot = {
            if (page?.takesLinks == true) {
                Foot {
                    Button(
                        stringResource(R.string.new_link),
                        onClick = { isAdding = true },
                        Modifier.fillMaxWidth(),
                        symbol = Design.drawable.add,
                    )
                }
            }
        },
        snackbar = snackbar,
    ) { inside ->
        val shown = page ?: return@RoomPage
        val rename = stringResource(R.string.rename)
        val delete = stringResource(R.string.delete)
        val change = { change: StepChange -> work.change(roadmap.id, step, change) }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(shown.links) { at, link ->
                val place = RowPlace.at(at, shown.links.size)
                val acts = listOf(
                    LineAct(rename, Design.drawable.edit) { renamed = link.url },
                    LineAct(delete, Design.drawable.delete, destroys = true) { change(StepChange.DeleteLink(link)) },
                )
                ActedRow(place, acts) { hold -> LinkRow(link, place, onTap = { opensLink(link) }, hold) }
            }

            if (shown.beside.links.isNotEmpty()) item { SectionHead(stringResource(R.string.only_you)) }
            itemsIndexed(shown.beside.links, key = { _, own -> own.id }) { at, own ->
                val place = RowPlace.at(at, shown.beside.links.size)
                val away = LineAct(delete, Design.drawable.delete, destroys = true) { change(StepChange.DeleteOwnLink(own.id)) }
                ActedRow(place, listOf(away)) { hold -> LinkRow(own.link, place, onTap = { opensLink(own.link) }, hold) }
            }
        }
    }

    val standing = page?.links?.find { it.url == renamed }
    val save: suspend (StepChange) -> Boolean = { change ->
        val refusal = work.changed(roadmap.id, step, change)
        if (refusal != null) work.refuse(refusal)
        refusal == null
    }
    LinkForm(isAdding || standing != null, standing, work.store, save) {
        isAdding = false
        renamed = null
    }
}

// A link's name and its address. The address of one that stands stays as it is.
@Composable
private fun LinkForm(
    isOpen: Boolean,
    standing: StepLink?,
    store: RoadmapStore,
    onSave: suspend (StepChange) -> Boolean,
    onClose: () -> Unit,
) {
    BottomSheet(isOpen, onClose) {
        val title = rememberTextFieldState(standing?.title.orEmpty())
        val address = rememberTextFieldState()
        val scope = rememberCoroutineScope()
        val fits = InputTransformation.maxLength(store.limits.linkTitle)

        var isNoAddress by rememberSaveable { mutableStateOf(false) }
        var isSaving by remember { mutableStateOf(false) }
        LaunchedEffect(address.text) { isNoAddress = false }

        val save = {
            isSaving = true
            scope.launch {
                val change = if (standing != null) {
                    StepChange.RetitleLink(standing, title.text.toString())
                } else {
                    store.address(address.text.toString())?.let { StepChange.AddLink(it.address, title.text.toString()) }
                }

                isNoAddress = change == null
                if (change != null && onSave(change)) onClose()
                isSaving = false
            }
            Unit
        }

        SheetHead(stringResource(if (standing == null) R.string.new_link else R.string.rename), onClose = onClose) {
            Button(
                stringResource(if (standing == null) R.string.add_steps else R.string.save_words),
                save,
                style = ButtonStyle.Text,
                size = ButtonSize.Small,
                state = when {
                    isSaving -> ButtonState.Working
                    standing == null && address.text.isBlank() -> ButtonState.Disabled
                    else -> ButtonState.Enabled
                },
            )
        }
        Column(
            Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(Space.side),
            Arrangement.spacedBy(Space.line),
        ) {
            Field(title, stringResource(R.string.link_title), inputTransformation = fits)
            if (standing == null) {
                Field(
                    address,
                    stringResource(R.string.link_address),
                    error = if (isNoAddress) stringResource(R.string.no_address) else null,
                )
            }
        }
    }
}
