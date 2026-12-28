package works.windmill.gym.workout

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.OnOff
import works.windmill.design.bars.Foot
import works.windmill.design.bars.fade
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.R
import works.windmill.gym.routines.FormRow
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.numbers

internal class ReceiptActs(val onSaves: (Boolean) -> Unit, val onKeep: (() -> Unit)?, val onDone: () -> Unit)

// What the workout came to: the whole of it in one line, the best it passed, and each movement beside its plan. Its routine
// takes the plan as it was changed on the way, if the person says so.
@Composable
internal fun ReceiptPage(
    receipt: Receipt,
    saving: Saving,
    savesPlan: Boolean,
    isSaving: Boolean,
    today: LocalDate,
    limits: Limits,
    acts: ReceiptActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val numbers = numbers(limits)
    val routine = receipt.routine.takeIf { saving != Saving.None }
    val count = receipt.lines.size + if (routine == null) 0 else 1

    PageColumn(
        bar = {},
        snackbar = snackbar,
        foot = {
            Foot {
                Button(
                    stringResource(R.string.receipt_done),
                    acts.onDone,
                    Modifier.fillMaxWidth(),
                    ButtonStyle.Filled,
                    state = if (isSaving) ButtonState.Working else ButtonState.Enabled,
                )
            }
        },
    ) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(bottom = inside.calculateBottomPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(
                start = Space.side,
                top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + Space.part,
                end = Space.side,
                bottom = Space.group,
            ),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            item("head") { Head(receipt, numbers, acts.onKeep) }
            receipt.record?.let { item("record") { RecordCard(it, numbers, today) } }

            itemsIndexed(receipt.lines) { at, line -> MovementLine(line, numbers, RowPlace.at(at, count)) }
            if (routine != null) {
                item("routine") { RoutineRow(routine, saving, savesPlan, acts.onSaves, RowPlace.at(count - 1, count)) }
            }
        }
    }
}

@Composable
private fun Head(receipt: Receipt, numbers: Numbers, onKeep: (() -> Unit)?) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Column(
        Modifier.fillMaxWidth().padding(bottom = Space.group - RowGap),
        Arrangement.spacedBy(Space.hair),
        Alignment.CenterHorizontally,
    ) {
        Text(
            stringResource(if (receipt.endedEarly) R.string.ended_early else R.string.well_done),
            Modifier.semantics { heading() },
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.headlineLarge,
        )
        Text(receipt.facts(numbers), color = quiet, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyLarge)

        if (receipt.isFirst && onKeep != null) KeepLine(onKeep)
    }
}

// Where something lies that was made here, and the way to an account that keeps it.
@Composable
internal fun KeepLine(onKeep: () -> Unit) {
    val here = onlyHere
    val accent = SpanStyle(MaterialTheme.colorScheme.primary, fontWeight = MaterialTheme.typography.labelLarge.fontWeight)
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val keep = stringResource(R.string.keep_it)

    Row(
        Modifier
            .clip(MaterialTheme.shapes.medium)
            .clickable(role = Role.Button, onClick = onKeep)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.line),
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(if (isTablet) Design.drawable.tablet_android else Design.drawable.smartphone), null, tint = quiet)
        Text(
            buildAnnotatedString {
                append("$here · ")
                withStyle(accent) { append(keep) }
            },
            color = quiet,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

// A new best arrives once, with one pulse and one touch.
@Composable
private fun RecordCard(record: Record, numbers: Numbers, today: LocalDate) {
    val words = record.words(numbers)
    val past = record.past(numbers, today)
    val spoken = "${stringResource(R.string.personal_record)}, ${words.spoken}, $past"

    val haptics = LocalHapticFeedback.current
    val motion = MaterialTheme.motionScheme
    val pulse = remember { Animatable(0f) }
    var hasArrived by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (hasArrived) return@LaunchedEffect
        hasArrived = true

        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        pulse.animateTo(1f, motion.fastSpatialSpec())
        pulse.animateTo(0f, motion.slowSpatialSpec())
    }

    ListRow(
        RowPlace.Alone,
        Modifier
            .padding(bottom = Space.side - RowGap)
            .graphicsLayer {
                scaleX = 1 + 0.04f * pulse.value
                scaleY = scaleX
            }
            .clearAndSetSemantics { contentDescription = spoken },
        lead = {
            Icon(painterResource(Design.drawable.workspace_premium), null, Modifier.padding(end = Space.hair), WindmillTheme.own.record)
        },
    ) {
        Column {
            Text(words.shown, color = WindmillTheme.own.record, style = MaterialTheme.typography.titleMedium)
            Text(past, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

// A movement and what was lifted, which stands at the end, or under the name where one line does not hold both.
@Composable
private fun MovementLine(line: ReceiptLine, numbers: Numbers, place: RowPlace) {
    val reading = line.reading(numbers)
    val changes = line.changes.map { it.words(numbers) }
    val comparison = line.comparison?.words(numbers)
    val spoken = (listOf(line.movement, reading.spoken) + changes + listOfNotNull(comparison)).joinToString(", ")
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodyMedium

    ListRow(place, Modifier.clearAndSetSemantics { contentDescription = spoken }, RowVoice.Body, padding = LinePadding) {
        NameAndReading(
            name = { Text(line.movement, style = MaterialTheme.typography.bodyLarge) },
            reading = { Text(reading.shown, color = quiet, style = small) },
            notes = {
                Column {
                    if (changes.isNotEmpty()) Text(changes.joinToString(", "), color = MaterialTheme.colorScheme.primary, style = small)
                    comparison?.let { Text(it, color = quiet, style = small) }
                }
            },
        )
    }
}

private val LinePadding = PaddingValues(horizontal = Space.side, vertical = 14.dp)

@Composable
private fun NameAndReading(name: @Composable () -> Unit, reading: @Composable () -> Unit, notes: @Composable () -> Unit) {
    Layout(
        content = {
            name()
            reading()
            notes()
        },
        Modifier.heightIn(min = 28.dp).fillMaxWidth(),
    ) { (title, lifted, noted), constraints ->
        val width = constraints.maxWidth
        val gap = Space.side.roundToPx()
        val wordsWidth = maxOf(title.maxIntrinsicWidth(Constraints.Infinity), noted.maxIntrinsicWidth(Constraints.Infinity))
        val liftedWidth = lifted.maxIntrinsicWidth(Constraints.Infinity)
        val isBeside = wordsWidth + gap + liftedWidth <= width

        val free = Constraints(maxWidth = if (isBeside) width - gap - liftedWidth else width)
        val first = title.measure(free)
        val second = lifted.measure(Constraints(maxWidth = width))
        val third = noted.measure(free)

        val words = first.height + third.height + if (isBeside) 0 else second.height
        val height = maxOf(words, second.height, constraints.minHeight)
        val top = (height - words) / 2

        layout(width, height) {
            first.placeRelative(0, top)
            if (isBeside) {
                second.placeRelative(width - second.width, (height - second.height) / 2)
                third.placeRelative(0, top + first.height)
            } else {
                second.placeRelative(0, top + first.height)
                third.placeRelative(0, top + first.height + second.height)
            }
        }
    }
}

// Takes the plan of this workout into the routine, or says why it cannot.
@Composable
private fun RoutineRow(routine: String, saving: Saving, savesPlan: Boolean, onSaves: (Boolean) -> Unit, place: RowPlace) {
    if (saving == Saving.RoutineChanged) {
        ListRow(place, voice = RowVoice.Quiet) {
            Text(stringResource(R.string.routine_changed_since, routine), style = MaterialTheme.typography.bodyLarge)
        }
        return
    }

    FormRow(
        stringResource(R.string.save_to_routine, routine),
        place,
        Modifier.semantics {
            role = Role.Switch
            toggleableState = ToggleableState(savesPlan)
        },
        acts = RowActs(onTap = { onSaves(!savesPlan) }),
    ) { OnOff(savesPlan) }
}
