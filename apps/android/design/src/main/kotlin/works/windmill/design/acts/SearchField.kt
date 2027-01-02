package works.windmill.design.acts

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import works.windmill.design.R
import works.windmill.design.theme.Space

// Where one types what to look for in the list beneath, which follows every letter. The keyboard's own key only puts the
// keyboard away. `within` narrows the search, and stands before the words. `clearSymbol` is for a field that has another
// cross beside it.
@Composable
fun SearchField(
    words: TextFieldState,
    hint: String?,
    modifier: Modifier = Modifier,
    within: (@Composable () -> Unit)? = null,
    clearSymbol: Int = R.drawable.close,
) {
    val focus = LocalFocusManager.current

    TextField(
        state = words,
        modifier = modifier.fillMaxWidth(),
        placeholder = hint?.let { { Text(it) } },
        leadingIcon = {
            // Material leaves 4 dp more before the words.
            Row(Modifier.padding(start = Space.side), verticalAlignment = Alignment.CenterVertically) {
                Icon(painterResource(R.drawable.search), contentDescription = null, Modifier.padding(end = Space.close))
                within?.let { Box(Modifier.padding(horizontal = Space.hair)) { it() } }
            }
        },
        trailingIcon = if (words.text.isEmpty()) null else ({
            IconButton(clearSymbol, stringResource(R.string.clear), onClick = { words.clearText() }, Modifier.padding(end = Space.hair))
        }),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        onKeyboardAction = { focus.clearFocus() },
        lineLimits = TextFieldLineLimits.SingleLine,
        shape = CircleShape,
        colors = fieldColours(),
    )
}
