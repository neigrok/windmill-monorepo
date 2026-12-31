package works.windmill.roadmap.details

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.design.acts.Field
import works.windmill.roadmap.kept.EditedText
import works.windmill.roadmap.kept.Typed
import works.windmill.roadmap.steps.oneLine

// How a field is written, and what to do once that has ended.
typealias WriteWords = (words: String, onEnd: (isMade: Boolean) -> Unit) -> Unit

// A line without a button to save it: it is written as its field is left, by a tap elsewhere, by Back or as the app is left.
// What could not be written gives way to what stands.
@Composable
internal fun WrittenField(
    stands: String,
    label: String,
    longest: Int,
    modifier: Modifier = Modifier,
    mayBeBlank: Boolean = true,
    severalLines: Boolean = false,
    onNext: KeyboardActionHandler? = null,
    onWrite: WriteWords,
) {
    val words = remember { EditedText().apply { follow(stands) } }
    val now by rememberUpdatedState(stands)
    val write by rememberUpdatedState(onWrite)
    var isFocused by remember { mutableStateOf(false) }

    val leave = {
        val typed = words.typed
        if (typed != null && typed.text.isBlank() && !mayBeBlank) {
            words.letGo()
        } else if (typed != null) {
            words.saved(typed)
            write(typed.text) { isMade -> if (!isMade) words.write(Typed(now, now)) }
        }
    }

    LaunchedEffect(stands) { words.follow(stands) }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { leave() }
    DisposableEffect(Unit) { onDispose { leave() } }

    Field(
        words.field,
        label,
        modifier.onFocusChanged {
            if (isFocused && !it.isFocused) leave()
            isFocused = it.isFocused
        },
        severalLines = severalLines,
        inputTransformation = oneLine(longest),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Next),
        onKeyboardAction = onNext,
    )
}
