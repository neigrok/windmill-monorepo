package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.byValue
import androidx.compose.foundation.text.input.maxLength
import androidx.compose.foundation.text.input.then
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType

// What a name takes: one line, however it was copied, and no more than the store does.
internal fun oneLine(longest: Int): InputTransformation = InputTransformation.maxLength(longest)
    .then(InputTransformation.byValue { _, typed -> if ('\n' in typed) typed.toString().replace('\n', ' ') else typed })

// Words on the page itself, without a box around them. A name is one line to the store however many it takes here.
@Composable
internal fun OpenField(
    words: TextFieldState,
    hint: String,
    style: TextStyle,
    longest: Int,
    modifier: Modifier = Modifier,
    isName: Boolean = false,
    type: KeyboardType = KeyboardType.Text,
    onNext: KeyboardActionHandler? = null,
) {
    val colours = MaterialTheme.colorScheme
    BasicTextField(
        state = words,
        modifier = modifier.fillMaxWidth().semantics { contentDescription = hint },
        inputTransformation = if (isName) oneLine(longest) else InputTransformation.maxLength(longest),
        textStyle = style.copy(color = colours.onSurface),
        keyboardOptions = KeyboardOptions(
            capitalization = if (type == KeyboardType.Uri) KeyboardCapitalization.None else KeyboardCapitalization.Sentences,
            keyboardType = type,
            imeAction = if (onNext == null) ImeAction.Default else ImeAction.Next,
        ),
        onKeyboardAction = onNext,
        lineLimits = TextFieldLineLimits.MultiLine(),
        cursorBrush = SolidColor(colours.primary),
        decorator = { field ->
            Box(propagateMinConstraints = true) {
                if (words.text.isEmpty()) Text(hint, color = colours.onSurfaceVariant, style = style)
                field()
            }
        },
    )
}
