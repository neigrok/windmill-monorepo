package works.windmill.roadmap.lists

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Plan
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.steps.OpenField
import works.windmill.roadmap.steps.PlannedStepRow
import works.windmill.roadmap.steps.RefusalLine
import works.windmill.roadmap.steps.planCounts

// How many steps of a plan are read back. The others are counted.
private const val FIRST_STEPS = 6

private val PlanTypes = arrayOf("text/markdown", "text/plain")

// A new roadmap: its name, and a plan to begin from, where there is one. The plan is read back before anything is made.
@Composable
fun NewRoadmapPage(
    draft: RoadmapDraft,
    work: RoadmapWork,
    onChange: (RoadmapDraft) -> Unit,
    onClose: () -> Unit,
    onNoText: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val latest by rememberUpdatedState(draft)
    val change by rememberUpdatedState(onChange)
    val scroll = rememberScrollState()
    val title = rememberTextFieldState(draft.title)
    val name = remember { FocusRequester() }
    var asks by rememberSaveable { mutableStateOf(false) }

    // The work holds what was read, so a page that comes back has it at once.
    var plan by retain { mutableStateOf<Plan?>(null) }
    LaunchedEffect(draft.planText) {
        val text = draft.planText
        plan = text?.let { work.read(it, into = null) }
        // The text of a long plan went with an app that was ended.
        if (text != null && plan == null) change(latest.withoutPlan())
    }

    LaunchedEffect(Unit) {
        if (draft.planText == null) name.requestFocus()
        snapshotFlow { title.text.toString() }.collect { if (it != latest.title) change(latest.copy(title = it)) }
    }
    // A plan names a roadmap that has no name yet, and takes that name with it.
    LaunchedEffect(draft.titleOfPlan) { if (title.text.toString() != draft.title) title.setTextAndPlaceCursorAtEnd(draft.title) }

    val leave = { if (draft.holdsWords) asks = true else onClose() }
    BackHandler(enabled = draft.holdsWords, onBack = leave)

    RoomPage(
        bar = {
            TopBar(stringResource(R.string.new_roadmap), lead = { CloseButton(leave) }) {
                Button(
                    stringResource(R.string.create),
                    onClick = { work.create(draft.made(plan)) },
                    style = ButtonStyle.Text,
                    size = ButtonSize.Small,
                    state = when {
                        work.isBusy -> ButtonState.Working
                        draft.canBeMade && (draft.planText == null || plan != null) -> ButtonState.Enabled
                        else -> ButtonState.Disabled
                    },
                )
            }
        },
        snackbar = snackbar,
    ) { inside ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(inside)
                .fade(scroll)
                .verticalScroll(scroll)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
        ) {
            OpenField(
                title,
                stringResource(R.string.name_your_roadmap),
                MaterialTheme.typography.headlineLarge,
                work.store.limits.roadmapTitle,
                Modifier.padding(horizontal = Space.side).focusRequester(name),
                isName = true,
            )

            val read = plan
            if (read != null) {
                ReadBack(remember(read, draft.title) { read.named(draft.title) }, onClear = { onChange(draft.withoutPlan()) })
            } else {
                StartFrom(draft, work, onChange = { change(it) }, onNoText)
            }
        }
    }

    if (asks) {
        Dialog(
            title = stringResource(R.string.discard_draft_question),
            yes = Answer(stringResource(R.string.discard_draft), destroys = true, act = onClose),
            onNo = { asks = false },
            no = stringResource(R.string.keep_writing),
        )
    }
}

@Composable
private fun StartFrom(draft: RoadmapDraft, work: RoadmapWork, onChange: (RoadmapDraft) -> Unit, onNoText: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val latest by rememberUpdatedState(draft)

    val pick = rememberLauncherForActivityResult(OpenDocument()) { chosen ->
        if (chosen == null) return@rememberLauncherForActivityResult

        scope.launch {
            when (val file = readFile(context, chosen)) {
                is ReadFile.Text -> {
                    val plan = work.read(file.text, into = null)
                    val fault = FileFault(FileFault.Kind.NotRead, file.name)
                    onChange(if (plan != null) latest.with(file.text, plan) else latest.copy(fault = fault))
                }
                is ReadFile.Failed -> onChange(latest.copy(fault = file.fault))
            }
        }
    }

    SectionHead(stringResource(R.string.start_from), voice = HeadVoice.Quiet)
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        ListRow(
            RowWords(stringResource(R.string.a_copied_plan)),
            voice = RowVoice.Body,
            place = RowPlace.Top,
            acts = RowActs(onTap = {
                scope.launch {
                    val text = copiedText(context, clipboard)
                    val plan = text?.let { work.read(it, into = null) }
                    if (text == null || plan == null) onNoText() else onChange(latest.with(text, plan))
                }
            }),
            lead = { SourceSymbol(Design.drawable.content_paste) },
        )
        ListRow(
            RowWords(stringResource(R.string.a_file)),
            voice = RowVoice.Body,
            place = RowPlace.Bottom,
            acts = RowActs(onTap = { pick.launch(PlanTypes) }),
            lead = { SourceSymbol(Design.drawable.folder_open) },
        )
    }

    val fault = draft.fault
    if (fault != null) {
        RefusalLine(faultWords(fault), Modifier.padding(horizontal = Space.side))
        return
    }
    QuietLine(stringResource(R.string.create_alone_plants_one_step))
}

@Composable
private fun SourceSymbol(symbol: Int) {
    Icon(painterResource(symbol), contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun faultWords(fault: FileFault): String {
    val name = fault.name ?: return stringResource(R.string.file_not_opened)

    return when (fault.kind) {
        FileFault.Kind.NotOpened -> stringResource(R.string.file_not_opened)
        FileFault.Kind.NotRead -> stringResource(R.string.file_not_read, name)
        FileFault.Kind.TooLarge -> stringResource(R.string.file_too_large, name)
    }
}

@Composable
private fun ReadBack(plan: Plan, onClear: () -> Unit) {
    val counts = planCounts(plan)
    val steps = remember(plan) { plan.steps.window(0, FIRST_STEPS) }

    SectionHead(stringResource(R.string.pasted_plan), voice = HeadVoice.Quiet) {
        Button(stringResource(R.string.clear_plan), onClear, style = ButtonStyle.Text, size = ButtonSize.Small)
    }
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        counts.forEachIndexed { at, (words, count) ->
            ListRow(RowWords(words, meta = count), voice = RowVoice.Body, place = RowPlace.at(at, counts.size))
        }
    }

    SectionHead(stringResource(R.string.first_steps), voice = HeadVoice.Quiet)
    for (step in steps) PlannedStepRow(step)
    if (plan.steps.count > steps.size) {
        QuietLine(counted(R.plurals.and_more, plan.steps.count - steps.size))
    }
}

@Composable
private fun QuietLine(words: String) {
    Text(
        words,
        Modifier.padding(horizontal = Space.side, vertical = Space.line),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}
