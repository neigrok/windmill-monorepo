package works.windmill.gym.routines

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.OnOff
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Space
import works.windmill.gym.R

// What a load is lifted with, which says how it is typed and counted.
internal class Loading(val equipment: Equipment, val isPair: Boolean, val isAssistable: Boolean) {
    // Where a band's help is an everyday number, a key turns the sign: a keyboard for numbers may have no minus.
    val hasSignKey get() = isAssistable && (equipment == Equipment.Bodyweight || equipment == Equipment.Other)
}

enum class TargetFault { Sets, Reps, LoadUnderZero, LoadTooBig }

// What of a target the store would refuse, so that its row can say it.
internal fun SetTarget.fault(limits: Limits, isAssistable: Boolean): TargetFault? {
    val kg = loadKg ?: 0.0

    return when {
        reps != null && reps !in 1..limits.reps -> TargetFault.Reps
        kg < 0 && !isAssistable -> TargetFault.LoadUnderZero
        kg !in -limits.loadKg.toDouble()..limits.loadKg.toDouble() -> TargetFault.LoadTooBig
        else -> null
    }
}

internal fun TargetsDraft.fault(limits: Limits, isAssistable: Boolean): TargetFault? {
    if (count > limits.sets) return TargetFault.Sets

    return sets.firstNotNullOfOrNull { it.fault(limits, isAssistable) }
}

@Composable
internal fun TargetFault.words(limits: Limits): String = when (this) {
    TargetFault.Sets -> stringResource(R.string.sets_out_of_range, limits.sets)
    TargetFault.Reps -> stringResource(R.string.reps_out_of_range, limits.reps)
    TargetFault.LoadUnderZero -> stringResource(R.string.load_not_under_zero)
    TargetFault.LoadTooBig -> stringResource(R.string.load_too_big, limits.loadKg)
}

// How many sets, and what each of them aims at: all of them alike, or one by one where they vary.
@Composable
internal fun TargetRows(targets: TargetsDraft, onTargets: (TargetsDraft) -> Unit, loading: Loading, limits: Limits) {
    val tooMany = TargetFault.Sets.takeIf { targets.count > limits.sets }
    val shared = targets.shared
    val help = loadHelp(loading.equipment, loading.isPair)

    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        CountRow(
            CountWords(R.string.sets, R.string.fewer_sets, R.string.more_sets, R.string.open_sets),
            count = targets.count,
            most = limits.sets,
            onCount = { onTargets(targets.withCount(it, limits.sets)) },
            place = if (targets.isOpen) RowPlace.Alone else RowPlace.Top,
            fault = tooMany?.words(limits),
        )

        if (!targets.isOpen && !targets.areVaried) {
            val fault = shared.fault(limits, loading.isAssistable)

            CountRow(
                CountWords(R.string.reps, R.string.fewer_reps, R.string.more_reps, R.string.max),
                count = shared.reps ?: 0,
                most = limits.reps,
                onCount = { onTargets(targets.withShared(shared.copy(reps = it.takeIf { it > 0 }))) },
                place = RowPlace.Middle,
                fault = fault.takeIf { it == TargetFault.Reps }?.words(limits),
            )
            LoadRow(
                shared.loadKg,
                onLoad = { onTargets(targets.withShared(shared.copy(loadKg = it))) },
                loading,
                limits,
                place = RowPlace.Middle,
                fault = fault.takeIf { it != TargetFault.Reps }?.words(limits),
            )
        }

        if (!targets.isOpen) VariedRow(targets.areVaried) { onTargets(targets.varied(it)) }
    }

    if (!targets.isOpen && help != null) QuietLine(stringResource(help))
    if (!targets.isOpen && targets.areVaried) {
        SetCard(targets, onTargets, loading, limits, Modifier.padding(top = Space.line))
    }
}

private class CountWords(val title: Int, val fewer: Int, val more: Int, val none: Int)

// A count between its two steps. It can be typed as well, and below one it is none.
@Composable
private fun CountRow(words: CountWords, count: Int, most: Int, onCount: (Int) -> Unit, place: RowPlace, fault: String?) {
    val input = remember(most) { countInput(longest = most.toString().length) }

    FormRow(stringResource(words.title), place, fault = fault) {
        StepButton(Design.drawable.remove, stringResource(words.fewer), isPossible = count > 0, onStep = { onCount(count - 1) })
        NumberField(
            Typed(count, read = { it.toIntOrNull() ?: 0 }, write = { if (it == 0) "" else it.toString() }, onValue = onCount),
            says = stringResource(words.title),
            whenEmpty = stringResource(words.none),
            input = input,
            keyboard = KeyboardType.Number,
            fault = fault,
            ground = Color.Transparent,
            narrowest = 56.dp,
        )
        StepButton(Design.drawable.add, stringResource(words.more), isPossible = count < most, onStep = { onCount(count + 1) })
    }
}

@Composable
private fun LoadRow(
    kg: Double?,
    onLoad: (Double?) -> Unit,
    loading: Loading,
    limits: Limits,
    place: RowPlace,
    fault: String?,
) {
    FormRow(stringResource(R.string.load), place, fault = fault) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Space.close, Alignment.End),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            LoadField(kg, onLoad, loading, limits, fault)
            Text(
                stringResource(loadUnit(loading.equipment, loading.isPair)),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

// Every set of its own. One opens in its place, and closes the one that was open.
@Composable
private fun SetCard(
    targets: TargetsDraft,
    onTargets: (TargetsDraft) -> Unit,
    loading: Loading,
    limits: Limits,
    modifier: Modifier = Modifier,
) {
    var open by rememberSaveable { mutableStateOf<Int?>(null) }

    Column(
        modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.large)
            .background(MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        targets.sets.forEachIndexed { at, target ->
            if (at > 0) HorizontalDivider(Modifier.padding(horizontal = Space.side), color = MaterialTheme.colorScheme.outlineVariant)

            SetRow(at, target, isOpen = open == at, onOpen = { open = at.takeIf { open != at } }, loading, limits) {
                onTargets(targets.withRow(at, it))
            }
        }
    }
}

// One set, which opens under itself. `isNext` marks the one that a workout logs now, and `onHold` opens its menu. What it
// leaves open begins at the `last` set of its movement, where that is known.
@Composable
internal fun SetRow(
    at: Int,
    target: SetTarget,
    isOpen: Boolean,
    onOpen: () -> Unit,
    loading: Loading,
    limits: Limits,
    modifier: Modifier = Modifier,
    isNext: Boolean = false,
    onHold: (() -> Unit)? = null,
    last: LastSet? = null,
    onTarget: (SetTarget) -> Unit,
) {
    val fault = target.fault(limits, loading.isAssistable)
    val ground = if (isOpen) MaterialTheme.colorScheme.surfaceContainerHigh else Color.Transparent
    val name = stringResource(R.string.set_number, at + 1)

    Column(Modifier.fillMaxWidth().background(ground)) {
        Row(
            modifier
                .fillMaxWidth()
                .combinedClickable(onLongClick = onHold, onClick = onOpen)
                .heightIn(min = 48.dp)
                .padding(horizontal = Space.side),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "${at + 1}",
                modifier = Modifier.widthIn(min = 32.dp).semantics { contentDescription = name },
                color = if (isOpen || isNext) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                shortTarget(target, numbers(limits), times = " × "),
                modifier = Modifier.weight(1f),
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyLarge,
            )
            if (isNext) {
                Box(Modifier.padding(end = Space.line).size(8.dp).background(MaterialTheme.colorScheme.primary, CircleShape))
            }
            Icon(
                painterResource(Design.drawable.keyboard_arrow_down),
                contentDescription = null,
                modifier = Modifier.size(20.dp).rotate(if (isOpen) 180f else 0f),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        if (isOpen) {
            Column(
                Modifier.padding(start = Space.side, end = Space.side, bottom = Space.side),
                verticalArrangement = Arrangement.spacedBy(Space.close),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
                    LoadField(
                        target.loadKg,
                        onLoad = { onTarget(target.copy(loadKg = it)) },
                        loading,
                        limits,
                        fault.takeIf { it != TargetFault.Reps }?.words(limits),
                        Modifier.weight(1f),
                        label = "${stringResource(R.string.load)} · ${stringResource(loadUnit(loading.equipment, loading.isPair))}",
                        lastKg = last?.loadKg,
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
                    val reps = target.reps ?: 0
                    val onReps = { next: Int -> onTarget(target.copy(reps = next.takeIf { it > 0 })) }

                    StepButton(Design.drawable.remove, stringResource(R.string.fewer_reps), reps > 0, { onReps(reps - 1) })
                    Text(
                        repsWords(target.reps),
                        modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                        color = MaterialTheme.colorScheme.onSurface,
                        textAlign = TextAlign.Center,
                        style = MaterialTheme.typography.titleLarge,
                    )
                    StepButton(
                        Design.drawable.add,
                        stringResource(R.string.more_reps),
                        isPossible = reps < limits.reps,
                        onStep = { onReps(if (target.reps == null && last != null) last.reps else reps + 1) },
                    )
                }
            }
        }

        fault?.let {
            Text(
                it.words(limits),
                modifier = Modifier.padding(start = Space.side, end = Space.side, bottom = Space.close),
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

// The load with the key that turns its sign, where its equipment has one. While there is none it shows the one of last time.
@Composable
internal fun LoadField(
    kg: Double?,
    onLoad: (Double?) -> Unit,
    loading: Loading,
    limits: Limits,
    fault: String?,
    modifier: Modifier = Modifier,
    label: String? = null,
    lastKg: Double? = null,
) {
    val numbers = numbers(limits)
    val begins = kg ?: lastKg
    val input = remember(numbers, loading.isAssistable) {
        numbers.loadInput(longest = limits.loadKg.toString().length, isSigned = loading.isAssistable)
    }

    if (loading.hasSignKey) {
        SignKey(isPossible = begins != null && begins != 0.0) { onLoad(begins?.let { -it }) }
    }
    NumberField(
        Typed(kg, read = numbers::typedLoad, write = { it?.let(numbers::load).orEmpty() }, onValue = onLoad),
        says = "${stringResource(R.string.load)}, ${stringResource(loadUnit(loading.equipment, loading.isPair))}",
        whenEmpty = lastKg?.let(numbers::load) ?: stringResource(R.string.last_time),
        input = input,
        keyboard = KeyboardType.Decimal,
        modifier = modifier,
        fault = fault,
        label = label,
    )
}

@Composable
private fun SignKey(isPossible: Boolean, onTurn: () -> Unit) {
    val says = stringResource(R.string.flip_the_sign)

    KeyButton(onTurn, isPossible) { Text("±", Modifier.semantics { contentDescription = says }, style = MaterialTheme.typography.titleMedium) }
}

@Composable
private fun VariedRow(isVaried: Boolean, onVaried: (Boolean) -> Unit) {
    FormRow(
        stringResource(R.string.varied_sets),
        RowPlace.Bottom,
        Modifier.semantics {
            role = Role.Switch
            toggleableState = ToggleableState(isVaried)
        },
        acts = RowActs(onTap = { onVaried(!isVaried) }),
    ) { OnOff(isVaried) }
}
