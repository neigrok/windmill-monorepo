package works.windmill.roadmap.steps

import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.byValue
import androidx.compose.foundation.text.input.maxLength
import androidx.compose.foundation.text.input.then
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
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

// Words on the page itself, without a box around them. A name is one line to the store however many it takes here.
@Composable
internal fun OpenField(
    words: TextFieldState,
    hint: String,
    style: TextStyle,
    longest: Int,
    modifier: Modifier = Modifier,
    isName: Boolean = false,
    onNext: KeyboardActionHandler? = null,
) {
    val colours = MaterialTheme.colorScheme
    val oneLine = InputTransformation.byValue { _, typed -> if ('\n' in typed) typed.toString().replace('\n', ' ') else typed }
    val fits = InputTransformation.maxLength(longest)

    BasicTextField(
        state = words,
        modifier = modifier.fillMaxWidth().semantics { contentDescription = hint },
        inputTransformation = if (isName) fits.then(oneLine) else fits,
        textStyle = style.copy(color = colours.onSurface),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.Sentences,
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
