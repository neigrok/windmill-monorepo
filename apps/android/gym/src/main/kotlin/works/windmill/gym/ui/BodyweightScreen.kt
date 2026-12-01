package works.windmill.gym.ui

import works.windmill.platform.R as PlatformR
import works.windmill.platform.design.WindmillType
import works.windmill.platform.design.WindmillSheet
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DateRange
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.key
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import kotlinx.coroutines.launch
import works.windmill.gym.R
import works.windmill.gym.presentation.Bodyweight
import works.windmill.gym.presentation.Readout
import works.windmill.gym.presentation.ChartWindow
import works.windmill.gym.presentation.DatedPoint
import works.windmill.gym.presentation.DatedSeries
import works.windmill.gym.presentation.ParsedWeight
import works.windmill.gym.presentation.WeighIn
import works.windmill.gym.store.BodyweightStore
import works.windmill.gym.store.Deletion
import works.windmill.gym.store.DeletionsStore
import works.windmill.gym.store.TrainingStore
import works.windmill.gym.store.WriteFailure
import works.windmill.platform.telemetry.LocalTelemetry
import androidx.compose.material3.ListItem
import androidx.compose.material3.IconButton
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.onClick
import works.windmill.platform.i18n.Words
import works.windmill.platform.i18n.formats
import works.windmill.platform.i18n.text

// What the bodyweight page draws: the drawn series, the series a held delete still stands on, and whether it is read.
@Stable
interface BodyweightState {
    val weighIns: List<WeighIn>
    val allWeighIns: List<WeighIn>
    val bodyweightRead: Boolean
}

// What the bodyweight page asks of the stores.
interface BodyweightEvents {
    suspend fun weighIn(dateLocal: String, weightKg: Double): WriteFailure?
    fun withhold(deletion: Deletion.Bodyweight)
}

// The bodyweight page over the room's stores.
class BodyweightBinding(private val bodyweight: BodyweightStore, private val deletions: DeletionsStore) : BodyweightState, BodyweightEvents {
    constructor(store: TrainingStore) : this(store.bodyweight, store.deletions)

    override val weighIns: List<WeighIn> get() = bodyweight.drawn
    override val allWeighIns: List<WeighIn> get() = bodyweight.allWeighIns
    override val bodyweightRead: Boolean get() = bodyweight.bodyweightRead

    override suspend fun weighIn(dateLocal: String, weightKg: Double): WriteFailure? = bodyweight.weighIn(dateLocal, weightKg)
    override fun withhold(deletion: Deletion.Bodyweight) = deletions.withhold(deletion)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WeighInSheet(
    initial: WeighIn?,
    fixedDate: LocalDate?,
    nowMs: Long,
    saving: Boolean,
    refusal: Words?,
    onSave: (String, Double) -> Unit,
    onDelete: (() -> Unit)?,
    onClose: () -> Unit,
    draftKey: String = fixedDate?.toString() ?: "new",
) {
    val colors = MaterialTheme.colorScheme
    val telemetry = LocalTelemetry.current
    val today = Bodyweight.today(nowMs)
    val formats = formats()
    var typed by rememberSaveable(draftKey) { mutableStateOf(initial?.let { Bodyweight.field(it.weightKg) } ?: "") }
    var dateLocal by rememberSaveable(draftKey) { mutableStateOf((fixedDate ?: initial?.date ?: today).toString()) }
    var edited by rememberSaveable(draftKey) { mutableStateOf(false) }
    var pickingDate by rememberSaveable(draftKey) { mutableStateOf(false) }
    var submitted by remember(draftKey) { mutableStateOf(false) }
    val date = fixedDate ?: LocalDate.parse(dateLocal)
    val parsed = Bodyweight.parse(typed)
    val weightFailure = (parsed as? ParsedWeight.Refused)?.why?.takeIf { edited }?.text()
    val dateFailure = Bodyweight.dateRefusal(date, today)?.text()
    val dateDescribed = stringResource(R.string.gym_bodyweight_date_described, Bodyweight.fullDay(date).text())
    val weightField = stringResource(R.string.gym_bodyweight_weight_field)
    val otherFailure = if (weightFailure == null) dateFailure ?: refusal?.text() else null
    val busy = saving || submitted
    val correction = fixedDate != null
    val gap = if (correction) 10.dp else 8.dp
    val focus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    BackHandler(enabled = busy) {}
    LaunchedEffect(submitted, saving, refusal) { if (!saving && refusal != null) submitted = false }
    LaunchedEffect(draftKey) {
        if (!pickingDate) {
            focus.requestFocus()
            keyboard?.show()
        }
    }

    fun save() {
        if (busy) return
        edited = true
        if (parsed !is ParsedWeight.Ok || dateFailure != null) return
        submitted = true
        onSave(date.toString(), parsed.weightKg)
    }
    fun cancelDate() {
        if (!pickingDate) return
        pickingDate = false
        telemetry.event("gym_action", mapOf("screen" to "bodyweight", "action" to "calendar_cancel", "outcome" to "ok"))
    }

    if (pickingDate) {
        val picker = rememberDatePickerState(
            initialSelectedDateMillis = date.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
            selectableDates = object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long): Boolean =
                    !LocalDate.ofEpochDay(Math.floorDiv(utcTimeMillis, 86_400_000)).isAfter(today)
                override fun isSelectableYear(year: Int): Boolean = year <= today.year
            },
        )
        val staged = picker.selectedDateMillis?.let { LocalDate.ofEpochDay(Math.floorDiv(it, 86_400_000)) }
        val usable = staged != null && Bodyweight.dateRefusal(staged, today) == null
        DatePickerDialog(onDismissRequest = ::cancelDate,
            confirmButton = {
                TextButton(onClick = {
                    if (staged != null && usable) {
                        dateLocal = staged.toString()
                        pickingDate = false
                        telemetry.event("gym_action", mapOf("screen" to "bodyweight", "action" to "calendar_confirm", "outcome" to "ok"))
                    }
                }, enabled = usable) { Text(stringResource(R.string.gym_bodyweight_use_date)) }
            },
            dismissButton = { TextButton(onClick = ::cancelDate) { Text(stringResource(PlatformR.string.platform_cancel)) } },
        ) { DatePicker(state = picker, modifier = Modifier.testTag("weigh-in-calendar")) }
    }

    fun openCalendar() {
        if (busy) return
        focusManager.clearFocus()
        keyboard?.hide()
        pickingDate = true
        telemetry.event("gym_action", mapOf("screen" to "bodyweight", "action" to "calendar_open", "outcome" to "ok"))
    }
    val savable = !busy && parsed is ParsedWeight.Ok && dateFailure == null

    // Both modes head the sheet with Close and its title and commit from the bottom, in thumb reach. A new weigh-in labels
    // its two fields; a correction keeps its field captions, its fixed day and Delete under the commit.
    Column(Modifier.fillMaxWidth().testTag("weigh-in-form").background(colors.surfaceContainer).imePadding().navigationBarsPadding()) {
        GymSheetBar(stringResource(R.string.gym_bodyweight_chip), onClose = onClose, closeEnabled = !busy)
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp).padding(top = gap, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(gap)) {
            if (correction) Text(stringResource(R.string.gym_bodyweight_weight), style = WindmillType.detailLabel, color = colors.onSurfaceVariant)
            OutlinedTextField(value = formats.shown(typed), onValueChange = { typed = formats.typed(it); edited = true },
                singleLine = true, enabled = !busy, isError = weightFailure != null,
                textStyle = GymType.weighInInput,
                label = if (correction) null else { { Text(stringResource(R.string.gym_bodyweight_weight)) } },
                suffix = { Text(stringResource(R.string.gym_readout_kg), style = WindmillType.paragraphLoose, color = colors.onSurfaceVariant) },
                supportingText = weightFailure?.let { line -> { Text(line, modifier = Modifier.padding(bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite }) } },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { save() }),
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).focusRequester(focus)
                    .semantics { contentDescription = weightField; weightFailure?.let { error(it) } },
            )
            if (correction) {
                Text(stringResource(R.string.gym_bodyweight_date), style = WindmillType.detailLabel, color = colors.onSurfaceVariant)
                Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(MaterialTheme.shapes.medium)
                    .background(colors.surface)
                    .semantics(mergeDescendants = true) {
                        contentDescription = dateDescribed
                        dateFailure?.let { error(it) }
                    }.padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Text(Bodyweight.fullDay(date).text(), modifier = Modifier.weight(1f), style = WindmillType.paragraph, color = colors.onSurfaceVariant)
                }
            } else {
                val press = remember { MutableInteractionSource() }
                val chooseDate = stringResource(R.string.gym_bodyweight_choose_date)
                LaunchedEffect(press) {
                    press.interactions.collect { if (it is PressInteraction.Release) openCalendar() }
                }
                OutlinedTextField(value = Bodyweight.fullDay(date).text(), onValueChange = {}, readOnly = true, enabled = !busy,
                    singleLine = true, isError = dateFailure != null, textStyle = GymType.weighInInput,
                    label = { Text(stringResource(R.string.gym_bodyweight_date)) },
                    trailingIcon = {
                        IconButton(onClick = ::openCalendar, enabled = !busy) {
                            Icon(Icons.Default.DateRange, chooseDate)
                        }
                    },
                    supportingText = dateFailure?.let { line -> { Text(line, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) } },
                    interactionSource = press,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).semantics {
                        contentDescription = dateDescribed
                        role = Role.Button
                        onClick(label = chooseDate) { openCalendar(); true }
                        dateFailure?.let { error(it) }
                    },
                )
            }
            (if (correction) otherFailure else refusal?.text().takeIf { weightFailure == null })?.let {
                Text(it, style = GymType.smallParagraph, color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = if (correction) 10.dp else 16.dp),
            verticalArrangement = Arrangement.spacedBy(gap)) {
            GymSheetCommit(stringResource(R.string.gym_bodyweight_save), enabled = savable, onClick = ::save, busy = busy)
            onDelete?.let { GymErrorTextButton(stringResource(R.string.gym_bodyweight_delete), it, Modifier.fillMaxWidth(), enabled = !busy) }
        }
    }
}

private val weighInSaver = listSaver<WeighIn?, Any?>(
    save = { it?.let { entry -> listOf(entry.dateLocal, entry.weightKg, entry.recordedAt) } ?: emptyList() },
    restore = { if (it.isEmpty()) null else WeighIn(it[0] as String, it[1] as Double, it[2] as Long?) },
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BodyweightScreen(state: BodyweightState, events: BodyweightEvents, backTo: String, onBack: () -> Unit, say: (String?) -> Unit,
    onDraftOpen: (Boolean) -> Unit = {}) {
    val colors = MaterialTheme.colorScheme
    val scope = rememberCoroutineScope()
    val nowMs = System.currentTimeMillis()
    val today = Bodyweight.today(nowMs)
    var window by rememberSaveable { mutableStateOf(ChartWindow.Ninety) }
    var repairing by rememberSaveable(stateSaver = weighInSaver) { mutableStateOf<WeighIn?>(null) }
    val currentDraftOpen by rememberUpdatedState(onDraftOpen)
    DisposableEffect(repairing) {
        currentDraftOpen(repairing != null)
        onDispose { currentDraftOpen(false) }
    }
    var saving by remember { mutableStateOf(false) }
    var closing by remember { mutableStateOf(false) }
    var refused by rememberSaveable { mutableStateOf<Words?>(null) }
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { !saving })
    val sheetStates = rememberSaveableStateHolder()
    val rows = Bodyweight.windowed(state.weighIns, ChartWindow.All, today)
    val standing = Bodyweight.windowed(state.allWeighIns, ChartWindow.All, today)
    val shown = Bodyweight.windowed(rows, window, today)

    fun close(after: () -> Unit = {}) {
        if (saving || closing) return
        closing = true
        scope.launch {
            try {
                sheetState.hide()
                repairing?.let { sheetStates.removeState(it.dateLocal) }
                repairing = null
                refused = null
                after()
            } finally { closing = false }
        }
    }

    GymScreen(title = stringResource(R.string.gym_bodyweight_title), onBack = onBack, backTo = backTo) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (!state.bodyweightRead) {
                Text(stringResource(R.string.gym_bodyweight_reading), style = WindmillType.body, color = colors.onSurfaceVariant)
            }
            if (standing.isEmpty()) {
                if (state.bodyweightRead) {
                    Text(stringResource(R.string.gym_bodyweight_nothing_yet), style = WindmillType.body, color = colors.onSurfaceVariant)
                }
            } else {
                if (state.bodyweightRead) {
                    Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(colors.surfaceContainer).padding(horizontal = 16.dp).padding(top = 12.dp, bottom = 16.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                            ChartWindow.entries.forEachIndexed { index, option ->
                                SegmentedButton(selected = window == option, onClick = { window = option },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                    shape = SegmentedButtonDefaults.itemShape(index, ChartWindow.entries.size),
                                    label = { Text(stringResource(option.named), style = GymType.windowOption) })
                            }
                        }
                        if (shown.isNotEmpty()) {
                            val zone = ZoneId.systemDefault()
                            val from = if (window == ChartWindow.Ninety) today.minusDays(89) else shown.first().date
                            val series = DatedSeries(shown.map { entry ->
                                DatedPoint(entry.dateLocal, entry.date.atStartOfDay(zone).toInstant().toEpochMilli(), entry.weightKg,
                                    Words.Message(R.string.gym_bodyweight_entry, listOf(Bodyweight.kilograms(entry.weightKg), Readout.date(entry.date))))
                            }, from.atStartOfDay(zone).toInstant().toEpochMilli(), today.atStartOfDay(zone).toInstant().toEpochMilli(),
                                zone, Bodyweight.maxGapDays)
                            DatedPlot(series, interaction = PlotInteraction.Select, valueLabel = Bodyweight::kilograms,
                                gapWords = { before, after ->
                                    val first = LocalDate.parse(before.id)
                                    val last = LocalDate.parse(after.id)
                                    if (first.year == last.year) Words.Message(R.string.gym_bodyweight_gap, listOf(Readout.dayMonth(first), Readout.dayMonth(last)))
                                    else Words.Message(R.string.gym_bodyweight_gap, listOf(Readout.date(first), Readout.date(last)))
                                },
                                onSelect = { point -> repairing = rows.firstOrNull { it.dateLocal == point.id } })
                        } else if (window == ChartWindow.Ninety && Bodyweight.windowed(standing, window, today).isEmpty()) {
                            Text(stringResource(R.string.gym_bodyweight_none_in_window), style = WindmillType.body, color = colors.onSurfaceVariant)
                        }
                        Text(Bodyweight.windowWords(window, shown.size).text(), style = WindmillType.supportingParagraph, color = colors.onSurfaceVariant)
                    }
                }
                if (rows.isNotEmpty()) {
                    Text(stringResource(R.string.gym_bodyweight_every_weigh_in), style = GymType.weighInListTitle, color = colors.onSurface)
                    Column {
                        rows.asReversed().forEach { entry ->
                            key(entry.dateLocal) {
                                DeleteSwipeRow(stringResource(R.string.gym_bodyweight_delete), onDelete = {
                                    say(null)
                                    events.withhold(Deletion.Bodyweight(entry.dateLocal))
                                    false
                                }) {
                                    ListItem(
                                        headlineContent = { Text(stringResource(R.string.gym_readout_kilograms, Bodyweight.kilograms(entry.weightKg).text()), style = WindmillType.labelParagraph, color = colors.onSurface) },
                                        supportingContent = { Text(Readout.date(entry.date).text(), style = WindmillType.supportingParagraph, color = colors.onSurfaceVariant) },
                                        modifier = Modifier.fillMaxWidth()
                                            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.gym_bodyweight_correct_weigh_in)) { repairing = entry },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    repairing?.let { open ->
        WindmillSheet(onDismissRequest = { close() }, onBack = { close() }, sheetState = sheetState,
            containerColor = colors.surfaceContainer, scrimColor = colors.scrim,
            contentWindowInsets = { WindowInsets(0, 0, 0, 0) }) {
            sheetStates.SaveableStateProvider(open.dateLocal) {
                WeighInSheet(initial = open, fixedDate = open.date, nowMs = nowMs,
                    saving = saving || closing, refusal = refused, draftKey = open.dateLocal,
                    onSave = { dateLocal, weightKg ->
                        if (!saving && !closing) {
                            saving = true
                            refused = null
                            scope.launch {
                                try {
                                    val failed = events.weighIn(dateLocal, weightKg)
                                    if (failed != null) refused = failed.says(R.string.gym_bodyweight_correct_no_answer)
                                    saving = false
                                    if (failed == null) close()
                                } finally { saving = false }
                            }
                        }
                    },
                    onDelete = { close { say(null); events.withhold(Deletion.Bodyweight(open.dateLocal)) } },
                    onClose = { close() },
                )
            }
        }
    }
}

private data class BodyweightPreviewState(override val weighIns: List<WeighIn>) : BodyweightState {
    override val allWeighIns: List<WeighIn> get() = weighIns
    override val bodyweightRead: Boolean = true
}

private object BodyweightPreviewEvents : BodyweightEvents {
    override suspend fun weighIn(dateLocal: String, weightKg: Double): WriteFailure? = null
    override fun withhold(deletion: Deletion.Bodyweight) = Unit
}

@Composable
private fun BodyweightPreview(state: BodyweightState) {
    GymPreview { BodyweightScreen(state, BodyweightPreviewEvents, backTo = "The log", onBack = {}, say = {}) }
}

@DarkAndDaylight
@Composable
private fun BodyweightSeriesPreview() {
    val today = LocalDate.now()
    BodyweightPreview(BodyweightPreviewState(listOf(83.4, 83.1, 82.9, 83.0, 82.6, 82.4).mapIndexed { index, kg ->
        WeighIn(today.minusDays(50L - index * 10L).toString(), kg)
    }))
}

@DarkAndDaylight
@Composable
private fun BodyweightEmptyPreview() = BodyweightPreview(BodyweightPreviewState(emptyList()))
