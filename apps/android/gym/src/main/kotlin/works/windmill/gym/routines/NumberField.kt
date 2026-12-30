package works.windmill.gym.routines

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.selectAll
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space

// A number as it is typed and as it is shown, which are one value: "72," is 72 already, and nothing is nothing.
class Typed<T>(val value: T, val read: (String) -> T, val write: (T) -> String, val onValue: (T) -> Unit)

// The letters of a number. While it is typed they stay the person's own; afterwards, and when something else changes the
// number, it is written anew.
@Composable
internal fun <T> numberText(number: Typed<T>, isTyping: Boolean): TextFieldState {
    val text = rememberTextFieldState(number.write(number.value))
    val current by rememberUpdatedState(number)

    LaunchedEffect(text) {
        snapshotFlow { text.text.toString() }.collect { typed ->
            val value = current.read(typed)
            if (value != current.value) current.onValue(value)
        }
    }
    LaunchedEffect(number.value, isTyping) {
        val typed = text.text.toString()
        val shown = number.write(number.value)
        if (typed != shown && (!isTyping || number.read(typed) != number.value)) text.setTextAndPlaceCursorAtEnd(shown)
    }
    // The first digit takes the place of the number that was there.
    LaunchedEffect(isTyping) { if (isTyping) text.edit { selectAll() } }

    return text
}

// A number in its own small field. `whenEmpty` says what no number means.
@Composable
internal fun <T> NumberField(
    number: Typed<T>,
    says: String,
    whenEmpty: String,
    input: InputTransformation,
    keyboard: KeyboardType,
    modifier: Modifier = Modifier,
    fault: String? = null,
    ground: Color = MaterialTheme.colorScheme.secondaryContainer,
    narrowest: Dp = 80.dp,
    label: String? = null,
) {
    val touches = remember { MutableInteractionSource() }
    val isTyping by touches.collectIsFocusedAsState()
    val text = numberText(number, isTyping)
    val focus = LocalFocusManager.current

    val shape = MaterialTheme.shapes.medium
    val ink = if (fault == null) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error
    val frame = when {
        fault != null -> MaterialTheme.colorScheme.error
        isTyping -> MaterialTheme.colorScheme.primary
        else -> Color.Transparent
    }
    val style = MaterialTheme.typography.titleMedium.copy(color = ink, textAlign = if (label == null) TextAlign.Center else TextAlign.Start)

    BasicTextField(
        state = text,
        modifier = modifier
            .background(if (isTyping || fault != null) MaterialTheme.colorScheme.secondaryContainer else ground, shape)
            .border(2.dp, frame, shape)
            .semantics {
                contentDescription = says
                if (fault != null) error(fault)
            },
        inputTransformation = input,
        textStyle = style,
        keyboardOptions = KeyboardOptions(keyboardType = keyboard, imeAction = ImeAction.Done),
        onKeyboardAction = { focus.clearFocus() },
        lineLimits = TextFieldLineLimits.SingleLine,
        interactionSource = touches,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        decorator = { field ->
            val letters = @Composable {
                Box(contentAlignment = if (label == null) Alignment.Center else Alignment.CenterStart) {
                    if (text.text.isEmpty()) Text(whenEmpty, style = style.copy(color = MaterialTheme.colorScheme.onSurfaceVariant), maxLines = 1)
                    field()
                }
            }

            if (label == null) {
                Box(
                    Modifier.width(IntrinsicSize.Max).widthIn(min = narrowest).heightIn(min = 48.dp).padding(horizontal = Space.close),
                    Alignment.Center,
                ) { letters() }
            } else {
                Column(Modifier.heightIn(min = 56.dp).padding(horizontal = Space.side, vertical = Space.hair)) {
                    Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
                    letters()
                }
            }
        },
    )
}

// One more or one fewer, and on and on while it is held.
@Composable
internal fun StepButton(symbol: Int, says: String, isPossible: Boolean, onStep: () -> Unit, modifier: Modifier = Modifier) {
    val touches = remember { MutableInteractionSource() }
    val isPressed by touches.collectIsPressedAsState()
    val step by rememberUpdatedState(onStep)
    val possible by rememberUpdatedState(isPossible)
    var hasRepeated by remember { mutableStateOf(false) }

    LaunchedEffect(isPressed) {
        if (!isPressed) return@LaunchedEffect

        hasRepeated = false
        delay(450.milliseconds)
        while (possible) {
            hasRepeated = true
            step()
            delay(90.milliseconds)
        }
    }

    // The finger that let go of a button that has repeated has had its steps.
    KeyButton({ if (hasRepeated) hasRepeated = false else step() }, isPossible, modifier, touches) {
        Icon(painterResource(symbol), contentDescription = says)
    }
}

// A key of a form, as square as a number's field is high.
@Composable
internal fun KeyButton(
    onClick: () -> Unit,
    isPossible: Boolean,
    modifier: Modifier = Modifier,
    touches: MutableInteractionSource? = null,
    content: @Composable () -> Unit,
) {
    FilledIconButton(
        onClick = onClick,
        modifier = modifier.size(48.dp).alpha(if (isPossible) 1f else RESTING),
        enabled = isPossible,
        shape = MaterialTheme.shapes.medium,
        colors = IconButtonDefaults.filledIconButtonColors(
            containerColor = MaterialTheme.colorScheme.secondaryContainer,
            contentColor = MaterialTheme.colorScheme.onSurface,
            disabledContainerColor = MaterialTheme.colorScheme.secondaryContainer,
            disabledContentColor = MaterialTheme.colorScheme.onSurface,
        ),
        interactionSource = touches,
        content = content,
    )
}
