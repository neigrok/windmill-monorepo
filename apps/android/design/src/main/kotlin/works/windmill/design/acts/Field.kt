package works.windmill.design.acts

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldColors
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R
import works.windmill.design.theme.RESTING

// Where one writes. `error` says what to do about it and stands in the place of `support`, a rule or a count. While what
// was written is checked, a ring turns at its end. Past `mostLines` it scrolls within itself.
@Composable
fun Field(
    words: TextFieldState,
    label: String,
    modifier: Modifier = Modifier,
    labelShown: Boolean = true,
    support: String? = null,
    error: String? = null,
    severalLines: Boolean = false,
    mostLines: Int = Int.MAX_VALUE,
    enabled: Boolean = true,
    isWorking: Boolean = false,
    inputTransformation: InputTransformation? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    onKeyboardAction: KeyboardActionHandler? = null,
) {
    val said = error ?: support

    TextField(
        state = words,
        modifier = modifier
            .fillMaxWidth()
            .alpha(if (enabled) 1f else RESTING)
            .semantics { if (!labelShown) contentDescription = label },
        enabled = enabled,
        label = if (labelShown) ({ Text(label) }) else null,
        trailingIcon = when {
            isWorking -> ({ Progress(ProgressSize.SmallLine, colour = MaterialTheme.colorScheme.primary) })
            error != null -> ({ Icon(painterResource(R.drawable.error), null) })
            else -> null
        },
        supportingText = if (said != null) ({ Text(said) }) else null,
        isError = error != null,
        inputTransformation = inputTransformation,
        keyboardOptions = keyboardOptions,
        onKeyboardAction = onKeyboardAction,
        lineLimits = if (severalLines) TextFieldLineLimits.MultiLine(maxHeightInLines = mostLines) else TextFieldLineLimits.SingleLine,
        shape = MaterialTheme.shapes.medium,
        colors = fieldColours(),
    )
}

// The one neutral fill, without a line under it, in every state: a mistake is said by its words and its symbol.
@Composable
internal fun fieldColours(): TextFieldColors {
    val ground = MaterialTheme.colorScheme.secondaryContainer
    val ink = MaterialTheme.colorScheme.onSurface
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val accent = MaterialTheme.colorScheme.primary

    return TextFieldDefaults.colors(
        disabledTextColor = ink,
        focusedContainerColor = ground,
        unfocusedContainerColor = ground,
        disabledContainerColor = ground,
        errorContainerColor = ground,
        cursorColor = accent,
        errorCursorColor = accent,
        focusedIndicatorColor = Color.Transparent,
        unfocusedIndicatorColor = Color.Transparent,
        disabledIndicatorColor = Color.Transparent,
        errorIndicatorColor = Color.Transparent,
        focusedLabelColor = quiet,
        unfocusedLabelColor = quiet,
        disabledLabelColor = quiet,
        errorLabelColor = quiet,
        disabledSupportingTextColor = quiet,
    )
}
