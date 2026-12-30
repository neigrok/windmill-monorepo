package works.windmill.gym.workout

import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.insert
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.Space
import works.windmill.design.theme.scaled
import works.windmill.design.theme.widest
import works.windmill.gym.R
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.Loading
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.StepButton
import works.windmill.gym.routines.Typed
import works.windmill.gym.routines.countInput
import works.windmill.gym.routines.loadUnit
import works.windmill.gym.routines.numberText
import works.windmill.gym.routines.numbers
import works.windmill.gym.routines.repsWords

// How much of the rack there is room for while a number is typed. On a low window the keyboard leaves none for the keys.
internal enum class RackRoom { Whole, NumberAndLog, OneRow }

// Which of its two numbers has the keyboard.
internal class RackTouches(val load: MutableInteractionSource, val reps: MutableInteractionSource)

// The set to be logged now: its load, by keys or typed over, its reps, and the one filled button of the page.
@Composable
internal fun Rack(
    draft: RackDraft,
    onDraft: (RackDraft) -> Unit,
    steps: List<LoadStep>,
    loading: Loading,
    limits: Limits,
    mostReps: Int,
    room: RackRoom,
    isTypingReps: Boolean,
    touches: RackTouches,
    shape: Shape,
    onLog: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val numbers = numbers(limits)
    val load = @Composable { own: Modifier ->
        LoadNumber(draft.loadKg, { onDraft(draft.copy(loadKg = it)) }, loading, limits, touches.load, own)
    }
    val reps = @Composable { own: Modifier -> RepsRow(draft.reps, { onDraft(draft.copy(reps = it)) }, mostReps, touches.reps, own) }
    val log = @Composable { own: Modifier -> LogSet(draft.lift, numbers, onLog, own) }

    Column(
        modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceContainerLow, shape)
            .navigationBarsPadding()
            .padding(horizontal = Space.side, vertical = Space.line),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        val whole = Modifier.fillMaxWidth()

        // The number that has the keyboard stays the same field, however the rest of the rack gives way to it.
        if (room == RackRoom.Whole || !isTypingReps) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
                load(Modifier.weight(1f))
                if (room == RackRoom.OneRow) log(Modifier)
            }
        }
        if (room == RackRoom.Whole) LoadKeys(draft.loadKg, { onDraft(draft.copy(loadKg = it)) }, steps, loading, numbers)
        if (room == RackRoom.Whole || isTypingReps) reps(whole)
        if (room != RackRoom.OneRow || isTypingReps) log(whole)
    }
}

@Composable
private fun LogSet(lift: Lift?, numbers: Numbers, onLog: () -> Unit, modifier: Modifier) {
    val spoken = lift?.let { pluralStringResource(R.plurals.log_set_of, it.reps, numbers.load(it.loadKg), "${it.reps}") }

    Button(
        stringResource(R.string.log_set),
        onLog,
        modifier.semantics { spoken?.let { contentDescription = it } },
        style = ButtonStyle.Filled,
    )
}

// The load as the largest thing on the page, with what it is counted in on its line. One that is too long is written
// smaller.
@Composable
internal fun LoadNumber(
    kg: Double?,
    onLoad: (Double?) -> Unit,
    loading: Loading,
    limits: Limits,
    touches: MutableInteractionSource,
    modifier: Modifier = Modifier,
) {
    val numbers = numbers(limits)
    val unit = stringResource(loadUnit(loading.equipment, loading.isPair))
    val unitStyle = MaterialTheme.typography.bodyLarge
    val style = MaterialTheme.typography.displayLarge
    val shown = kg?.let(numbers::load) ?: "0"
    val says = "${stringResource(R.string.load)}, $unit"
    val input = remember(numbers, loading.isAssistable) {
        numbers.loadInput(longest = limits.loadKg.toString().length, isSigned = loading.isAssistable)
    }

    BoxWithConstraints(modifier) {
        val free = maxWidth - widest(listOf(unit), unitStyle) - Space.line - Space.close
        val size = (free / widest(listOf(shown), style)).coerceIn(0.4f, 1f)

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.line, Alignment.CenterHorizontally)) {
            TypedNumber(
                Typed(kg, read = numbers::typedLoad, write = { it?.let(numbers::load).orEmpty() }, onValue = onLoad),
                says,
                style.scaled(size),
                input,
                KeyboardType.Decimal,
                touches,
                Modifier.alignByBaseline().width(IntrinsicSize.Max).widthIn(min = 48.dp),
            )
            Text(unit, Modifier.alignByBaseline(), color = MaterialTheme.colorScheme.onSurfaceVariant, style = unitStyle)
        }
    }
}

// The keys that change the load, and first the one that turns its sign, where that is an everyday number.
@Composable
private fun LoadKeys(kg: Double?, onLoad: (Double) -> Unit, steps: List<LoadStep>, loading: Loading, numbers: Numbers) {
    val unit = stringResource(loadUnit(loading.equipment, loading.isPair))
    val turn = stringResource(R.string.flip_the_sign)
    val labels = steps.map { numbers.step(it.byKg) }
    val style = MaterialTheme.typography.titleMedium
    val longest = widest(labels, style)

    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val count = steps.size + if (loading.hasSignKey) 1 else 0
        val place = (maxWidth - Space.close * (count - 1)) / count - Space.close
        val fitting = style.scaled((place / longest).coerceIn(0.5f, 1f))

        Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
            if (loading.hasSignKey) LoadKey("±", turn, fitting, Modifier.weight(1f)) { onLoad(-(kg ?: 0.0) + 0.0) }

            steps.forEachIndexed { at, step ->
                LoadKey(labels[at], "${labels[at]} $unit", fitting, Modifier.weight(1f)) { onLoad(step.toKg) }
            }
        }
    }
}

@Composable
private fun LoadKey(words: String, says: String, style: TextStyle, modifier: Modifier, onTap: () -> Unit) {
    val haptics = LocalHapticFeedback.current

    FilledTonalButton(
        onClick = {
            haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
            onTap()
        },
        modifier = modifier.heightIn(min = 48.dp).semantics { contentDescription = says },
        shape = MaterialTheme.shapes.medium,
        colors = ButtonDefaults.filledTonalButtonColors(contentColor = MaterialTheme.colorScheme.onSurface),
        contentPadding = PaddingValues(Space.hair),
    ) { Text(words, softWrap = false, style = style) }
}

// The reps between one fewer and one more. The number is typed in its place, before the word for them.
@Composable
internal fun RepsRow(
    reps: Int?,
    onReps: (Int?) -> Unit,
    most: Int,
    touches: MutableInteractionSource,
    modifier: Modifier = Modifier,
) {
    val haptics = LocalHapticFeedback.current
    val input = remember(most) { countInput(longest = most.toString().length) }
    val step = { next: Int ->
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
        onReps(next)
    }
    val words = repsWords(reps ?: 0)
    val number = "${reps ?: 0}"

    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
        StepButton(
            Design.drawable.remove,
            stringResource(R.string.fewer_reps),
            isPossible = (reps ?: 0) > 1,
            onStep = { step((reps ?: 0) - 1) },
            Modifier.width(56.dp),
        )
        TypedNumber(
            Typed(reps, read = { it.toIntOrNull() }, write = { it?.toString().orEmpty() }, onValue = onReps),
            says = stringResource(R.string.reps),
            style = MaterialTheme.typography.titleLarge,
            input = input,
            keyboard = KeyboardType.Number,
            touches = touches,
            modifier = Modifier.weight(1f),
            before = words.substringBefore(number),
            after = words.substringAfter(number),
        )
        StepButton(
            Design.drawable.add,
            stringResource(R.string.more_reps),
            isPossible = (reps ?: 0) < most,
            onStep = { step((reps ?: 0) + 1) },
            Modifier.width(56.dp),
        )
    }
}

// A number that is typed where it stands, without a field drawn around it. A tap chooses the whole of it. The
// words `before` and `after` it are not typed.
@Composable
private fun <T> TypedNumber(
    number: Typed<T>,
    says: String,
    style: TextStyle,
    input: InputTransformation,
    keyboard: KeyboardType,
    touches: MutableInteractionSource,
    modifier: Modifier = Modifier,
    before: String = "",
    after: String = "",
) {
    val isTyping by touches.collectIsFocusedAsState()
    val text = numberText(number, isTyping)
    val focus = LocalFocusManager.current
    val written = style.copy(color = MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.Center)
    val surround = OutputTransformation {
        insert(length, after)
        insert(0, before)
    }

    BasicTextField(
        state = text,
        modifier = modifier.heightIn(min = 48.dp).semantics { contentDescription = says },
        inputTransformation = input,
        textStyle = written,
        keyboardOptions = KeyboardOptions(keyboardType = keyboard, imeAction = ImeAction.Done),
        onKeyboardAction = { focus.clearFocus() },
        lineLimits = TextFieldLineLimits.SingleLine,
        interactionSource = touches,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        outputTransformation = surround,
        decorator = { field ->
            Box(contentAlignment = Alignment.Center) {
                if (text.text.isEmpty() && after.isEmpty()) {
                    Text("0", style = written.copy(color = MaterialTheme.colorScheme.onSurfaceVariant), maxLines = 1)
                }
                field()
            }
        },
    )
}
