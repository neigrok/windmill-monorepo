package works.windmill.gym.log

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.math.RoundingMode
import java.time.LocalDate
import kotlinx.coroutines.flow.drop
import works.windmill.design.R as Design
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space
import works.windmill.design.theme.scaled
import works.windmill.design.theme.widest
import works.windmill.gym.R
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.FormVerb
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.asksBeforeLeaving

// What letters say of a weight: kilograms, or why they are none that can be kept.
internal sealed interface TypedWeight {
    data class Kg(val kg: Double) : TypedWeight

    enum class Fault : TypedWeight { NotANumber, TwoMarks, OutOfRange }

    companion object {
        fun read(text: String, mark: Char, limits: WeightLimits): TypedWeight {
            if (text.none { it in '0'..'9' }) return Fault.NotANumber
            if (text.count { it == mark } > 1) return Fault.TwoMarks

            val typed = text.replace(mark, '.').toBigDecimalOrNull() ?: return Fault.NotANumber
            if (typed < limits.leastKg.toBigDecimal() || typed > limits.mostKg.toBigDecimal()) return Fault.OutOfRange

            return Kg(typed.setScale(limits.decimals, RoundingMode.HALF_UP).toDouble())
        }
    }
}

internal class WeighInActs(
    val onChange: (WeighInDraft) -> Unit,
    val onSave: (kg: Double) -> Unit,
    val onDelete: () -> Unit,
    val onClose: () -> Unit,
)

// A weight for today or a day before, or one that is put right on its day.
@Composable
internal fun WeighInSheet(
    isOpen: Boolean,
    draft: WeighInDraft,
    today: LocalDate,
    limits: WeightLimits,
    numbers: Numbers,
    isSaving: Boolean,
    acts: WeighInActs,
    snackbar: @Composable () -> Unit,
) {
    val isChanged = draft.typed != draft.openedKg?.let(numbers::load).orEmpty()
    val leave = asksBeforeLeaving(isOpen && isChanged, stringResource(R.string.discard_changes), acts.onClose)

    BottomSheet(
        isOpen,
        acts.onClose,
        mayClose = {
            if (isChanged) leave()
            !isChanged
        },
    ) { WeighInForm(draft, today, limits, numbers, isSaving, acts, leave, snackbar) }
}

@Composable
private fun ColumnScope.WeighInForm(
    draft: WeighInDraft,
    today: LocalDate,
    limits: WeightLimits,
    numbers: Numbers,
    isSaving: Boolean,
    acts: WeighInActs,
    onLeave: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val now by rememberUpdatedState(draft)
    val change by rememberUpdatedState(acts.onChange)
    val focus = LocalFocusManager.current
    val typed = TypedWeight.read(draft.typed, numbers.mark, limits)
    var fault by rememberSaveable { mutableStateOf<TypedWeight.Fault?>(null) }
    var isChoosing by rememberSaveable { mutableStateOf(false) }

    SheetHead(stringResource(R.string.weigh_in), onClose = onLeave) {
        FormVerb(
            R.string.save,
            onClick = { if (typed is TypedWeight.Kg) acts.onSave(typed.kg) },
            isReady = typed is TypedWeight.Kg && typed.kg != draft.openedKg && fault == null,
            isWorking = isSaving,
        )
    }

    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
        WeightField(
            draft.typed,
            onType = {
                fault = null
                change(now.copy(typed = it))
            },
            onDone = { fault = typed as? TypedWeight.Fault },
            fault?.let { faultWords(it, limits) },
            numbers,
            isAway = isChoosing,
        )

        DateRow(draft, today, logDates(today)) {
            focus.clearFocus()
            isChoosing = true
        }
        if (!draft.isNew) {
            ActRow(
                stringResource(R.string.delete_weigh_in),
                Design.drawable.delete,
                RowPlace.Bare,
                onTap = acts.onDelete,
                destroys = true,
            )
        }
        snackbar()
    }

    if (isChoosing) {
        DayPicker(
            draft.date,
            today,
            onChoose = {
                isChoosing = false
                change(now.copy(day = "$it"))
            },
            onClose = { isChoosing = false },
        )
    }
}

@Composable
private fun faultWords(fault: TypedWeight.Fault, limits: WeightLimits): String = when (fault) {
    TypedWeight.Fault.NotANumber -> stringResource(R.string.weight_not_a_number)
    TypedWeight.Fault.TwoMarks -> stringResource(R.string.one_mark_only)
    TypedWeight.Fault.OutOfRange -> stringResource(R.string.weight_out_of_range, "${limits.leastKg}", "${limits.mostKg}")
}

// The one number of the sheet. What is wrong with it is said once it is done, and goes with the next key. The keyboard
// leaves while a day is chosen.
@Composable
private fun WeightField(
    typed: String,
    onType: (String) -> Unit,
    onDone: () -> Unit,
    fault: String?,
    numbers: Numbers,
    isAway: Boolean,
) {
    val text = rememberTextFieldState(typed)
    val type by rememberUpdatedState(onType)
    val done by rememberUpdatedState(onDone)
    val touches = remember { MutableInteractionSource() }
    val isTyping by touches.collectIsFocusedAsState()
    val requester = remember { FocusRequester() }

    LaunchedEffect(text) { snapshotFlow { text.text.toString() }.drop(1).collect { type(it) } }
    LaunchedEffect(isAway) { if (!isAway) requester.requestFocus() }
    LaunchedEffect(isTyping) { if (!isTyping && text.text.isNotEmpty()) done() }

    val says = stringResource(R.string.weight)
    val unit = stringResource(R.string.kg)
    val unitStyle = MaterialTheme.typography.bodyLarge
    val ink = if (fault == null) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error
    val style = MaterialTheme.typography.displayLarge

    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = Space.side)) {
        val free = maxWidth - widest(listOf(unit), unitStyle) - Space.line - Space.close
        val size = (free / widest(listOf(text.text.toString().ifEmpty { "0" }), style)).coerceIn(0.4f, 1f)

        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.line, Alignment.CenterHorizontally)) {
            BasicTextField(
                text,
                Modifier
                    .alignByBaseline()
                    .width(IntrinsicSize.Max)
                    .widthIn(min = 4.dp)
                    .focusRequester(requester)
                    .semantics {
                        contentDescription = "$says, $unit"
                        if (fault != null) error(fault)
                    },
                inputTransformation = remember(numbers) { weightInput(numbers.mark) },
                textStyle = style.scaled(size).copy(color = ink),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                onKeyboardAction = { onDone() },
                lineLimits = TextFieldLineLimits.SingleLine,
                interactionSource = touches,
                cursorBrush = SolidColor(if (fault == null) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error),
            )
            Text(unit, Modifier.alignByBaseline(), color = MaterialTheme.colorScheme.onSurfaceVariant, style = unitStyle)
        }
    }

    if (fault != null) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.side, vertical = Space.close)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(Space.close, Alignment.CenterHorizontally),
            Alignment.CenterVertically,
        ) {
            val error = MaterialTheme.colorScheme.error
            Icon(painterResource(Design.drawable.warning), contentDescription = null, Modifier.size(20.dp), error)
            Text(fault, color = error, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

// Digits and decimal marks, as many as there may be of a weight and a few more. Either mark is the one of the language.
private fun weightInput(mark: Char) = InputTransformation {
    for (at in 0 until length) if (charAt(at) == ',' || charAt(at) == '.') replace(at, at + 1, "$mark")

    if (length > 8 || !asCharSequence().all { it in '0'..'9' || it == mark }) revertAllChanges()
}

@Composable
private fun DateRow(draft: WeighInDraft, today: LocalDate, dates: LogDates, onTap: () -> Unit) {
    val day = if (draft.isNew && draft.date == today) stringResource(Design.string.today) else dates.full(draft.date)

    ListRow(
        RowWords(stringResource(R.string.weigh_in_date), day),
        Modifier.heightIn(min = 72.dp).padding(horizontal = Space.side),
        voice = RowVoice.Body,
        place = RowPlace.Bare,
        acts = if (draft.isNew) RowActs(onTap) else null,
        padding = PaddingValues(horizontal = Space.side, vertical = Space.close),
        trail = if (draft.isNew) {
            { Icon(painterResource(Design.drawable.keyboard_arrow_down), contentDescription = null, Modifier.size(20.dp)) }
        } else {
            null
        },
    )
}
