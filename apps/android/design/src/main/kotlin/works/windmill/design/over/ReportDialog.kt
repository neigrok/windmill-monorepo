package works.windmill.design.over

import androidx.annotation.StringRes
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.maxLengthTrim
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.R
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.Field
import works.windmill.design.theme.largeText
import works.windmill.design.words.number

// How many times over the limit a text is still taken, for a person to shorten it.
private const val TAKEN_TIMES = 4

// What is said under the words stays in sight, however many there are.
private const val MOST_LINES = 5
private const val MOST_LARGE_LINES = 3

// Why a report did not come through.
enum class ReportTrouble(@param:StringRes val words: Int) {
    NoConnection(R.string.report_needs_a_connection),
    NotTaken(R.string.report_not_sent),
}

// Tells Windmill about what somebody was shown. It says what is sent before anything is, and the words stay where that did
// not come through.
@Composable
fun ReportDialog(
    title: String,
    whatItHolds: String,
    words: TextFieldState,
    mostLetters: Int,
    trouble: ReportTrouble?,
    isSending: Boolean,
    onSend: () -> Unit,
    onNo: () -> Unit,
) {
    val tooLongBy = words.text.length - mostLetters
    val state = when {
        isSending -> ButtonState.Working
        tooLongBy > 0 -> ButtonState.Disabled
        else -> ButtonState.Enabled
    }
    val fault = when {
        isSending -> null
        tooLongBy > 0 -> stringResource(R.string.too_long, number(tooLongBy), number(mostLetters))
        else -> trouble?.let { stringResource(it.words) }
    }

    Dialog(
        title,
        yes = Answer(stringResource(R.string.send), state = state, act = onSend),
        onNo = onNo,
        text = whatItHolds,
        no = stringResource(R.string.cancel),
    ) {
        Field(
            words,
            stringResource(R.string.what_is_wrong),
            error = fault,
            severalLines = true,
            mostLines = if (largeText) MOST_LARGE_LINES else MOST_LINES,
            inputTransformation = InputTransformation.maxLengthTrim(mostLetters * TAKEN_TIMES),
        )
    }
}
