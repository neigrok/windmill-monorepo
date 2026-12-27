package works.windmill.design.acts

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import works.windmill.design.R

// Where one types what to look for in the list beneath, which follows every letter. The keyboard's own key only puts the
// keyboard away.
@Composable
fun SearchField(words: TextFieldState, hint: String, modifier: Modifier = Modifier) {
    val focus = LocalFocusManager.current

    TextField(
        state = words,
        modifier = modifier.fillMaxWidth(),
        placeholder = { Text(hint) },
        leadingIcon = { Icon(painterResource(R.drawable.search), contentDescription = null) },
        trailingIcon = if (words.text.isEmpty()) null else ({
            IconButton(R.drawable.close, stringResource(R.string.clear), onClick = { words.clearText() })
        }),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        onKeyboardAction = { focus.clearFocus() },
        lineLimits = TextFieldLineLimits.SingleLine,
        shape = CircleShape,
        colors = fieldColours(),
    )
}
