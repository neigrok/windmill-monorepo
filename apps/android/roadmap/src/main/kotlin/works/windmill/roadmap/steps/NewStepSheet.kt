package works.windmill.roadmap.steps

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.StepList
import works.windmill.roadmap.board.StateSymbol
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.Landing
import works.windmill.roadmap.kept.Limits
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.refusalWords
import works.windmill.roadmap.stepTitle

// A new step: its name, a description, and where it will stand, under which its places are unfolded. A name and what
// was picked are let go without a word, and a description or a link is asked about first.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewStepSheet(
    draft: StepDraft,
    isOpen: Boolean,
    roadmap: OpenRoadmap,
    limits: Limits,
    isBusy: Boolean,
    onChange: (StepDraft) -> Unit,
    onCreate: () -> Unit,
    onList: (StepList) -> Unit,
    onKinds: () -> Unit,
    onClose: () -> Unit,
) {
    val latest by rememberUpdatedState(draft)
    val change by rememberUpdatedState(onChange)
    val open by rememberUpdatedState(isOpen)
    var asksToDiscard by rememberSaveable { mutableStateOf(false) }

    val sheet = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { next ->
            val asks = open && next == SheetValue.Hidden && latest.asksBeforeClosing
            if (asks) asksToDiscard = true
            !asks
        },
    )

    LaunchedEffect(isOpen) { if (!isOpen) sheet.hide() }
    if (!isOpen && !sheet.isVisible) return

    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = sheet,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        // Left to itself the sheet takes its ink from another ground that is as white as this one.
        contentColor = MaterialTheme.colorScheme.onSurface,
        scrimColor = MaterialTheme.colorScheme.scrim,
    ) { StepForm(draft, roadmap, limits, isBusy, onChange = { change(it) }, onCreate, onList, onKinds) }

    if (asksToDiscard) {
        Dialog(
            title = stringResource(R.string.discard_step_question),
            yes = Answer(stringResource(R.string.discard_step), destroys = true, act = onClose),
            onNo = { asksToDiscard = false },
            no = stringResource(Design.string.cancel),
        )
    }
}

@Composable
private fun StepForm(
    draft: StepDraft,
    roadmap: OpenRoadmap,
    limits: Limits,
    isBusy: Boolean,
    onChange: (StepDraft) -> Unit,
    onCreate: () -> Unit,
    onList: (StepList) -> Unit,
    onKinds: () -> Unit,
) {
    val title = rememberTextFieldState(draft.step.title)
    val description = rememberTextFieldState(draft.step.description)
    val focus = LocalFocusManager.current
    val latest by rememberUpdatedState(draft)
    val name = remember { FocusRequester() }
    val more = remember { FocusRequester() }
    val landing by produceState<Landing?>(null, roadmap, draft.step.requires) { value = roadmap.landing(draft.step.requires) }
    val page by produceState<StepPage?>(null, roadmap, draft.step.places) { value = roadmap.page(draft.step.places) }

    LaunchedEffect(Unit) {
        if (!draft.isUnfolded) name.requestFocus()
        snapshotFlow { title.text.toString() to description.text.toString() }.collect { (typed, told) ->
            if (typed != latest.step.title || told != latest.step.description) {
                onChange(latest.copy(step = latest.step.copy(title = typed, description = told), refusal = null))
            }
        }
    }

    Column(Modifier.imePadding().padding(bottom = Space.line)) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).animateContentSize()) {
            // The keyboard needs the room that the places take.
            Column(
                Modifier.padding(horizontal = Space.group).onFocusChanged {
                    if (it.hasFocus && latest.isUnfolded) onChange(latest.copy(isUnfolded = false))
                },
            ) {
                Text(
                    stringResource(R.string.new_step),
                    Modifier.semantics { heading() },
                    style = MaterialTheme.typography.titleLargeEmphasized,
                )
                OpenField(
                    title,
                    stringResource(R.string.name_this_step),
                    MaterialTheme.typography.headlineLarge,
                    limits.stepTitle,
                    Modifier.padding(top = Space.close).focusRequester(name),
                    isName = true,
                    onNext = { more.requestFocus() },
                )
                OpenField(
                    description,
                    stringResource(R.string.description),
                    MaterialTheme.typography.bodyLarge,
                    limits.description,
                    Modifier.heightIn(min = 32.dp).padding(top = Space.hair).focusRequester(more),
                )
            }

            LandingLine(landing, page?.step?.row?.kind, draft.isUnfolded) {
                focus.clearFocus()
                onChange(latest.copy(isUnfolded = !latest.isUnfolded))
            }
            if (draft.isUnfolded) {
                page?.let { shown ->
                    StepPlaces(shown, roadmap, hasOthers = roadmap.counts.total > 0, onList, onKinds) {
                        onChange(latest.copy(step = latest.step.with(it), refusal = null))
                    }
                }
            }
            draft.refusal?.let { RefusalLine(refusalWords(it), Modifier.padding(horizontal = Space.group)) }
        }

        Button(
            stringResource(R.string.create),
            onCreate,
            Modifier.fillMaxWidth().padding(top = Space.close).padding(horizontal = Space.group),
            style = ButtonStyle.Filled,
            state = when {
                isBusy -> ButtonState.Working
                draft.canBeMade -> ButtonState.Enabled
                else -> ButtonState.Disabled
            },
        )
    }
}

// Where the step will stand, and what it would wait for there. The line keeps its place until that is known, and unfolds the
// rows that change it.
@Composable
private fun LandingLine(landing: Landing?, kind: Kind?, isUnfolded: Boolean, onFold: () -> Unit) {
    val turn by animateFloatAsState(if (isUnfolded) 180f else 0f, label = "the fold's arrow")

    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onFold).semantics {
            if (isUnfolded) collapse { onFold(); true } else expand { onFold(); true }
        }.padding(horizontal = Space.group),
        horizontalArrangement = Arrangement.spacedBy(Space.line),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (landing == null || kind == null) return@Row

        val words = when (landing.state) {
            StepState.UpNext, StepState.Done -> stringResource(R.string.lands_in_up_next)
            StepState.Locked -> if (landing.waitsFor == 1) {
                stringResource(R.string.lands_in_locked, stepTitle(landing.needs))
            } else {
                counted(R.plurals.lands_in_locked_after, landing.waitsFor)
            }
        }
        Box(Modifier.size(20.dp), Alignment.Center) { StateSymbol(landing.state, kind.hue.colour, Modifier.size(20.dp)) }
        Text(
            words,
            Modifier.weight(1f),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
        Icon(
            painterResource(Design.drawable.keyboard_arrow_down),
            contentDescription = null,
            Modifier.rotate(turn),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

// Why what was asked for was not done, where the person looks. TalkBack says it as it appears.
@Composable
internal fun RefusalLine(words: String, modifier: Modifier = Modifier) {
    Text(
        words,
        modifier.padding(vertical = Space.close).semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodyMedium,
    )
}
