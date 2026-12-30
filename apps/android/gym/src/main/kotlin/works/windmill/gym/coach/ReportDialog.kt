package works.windmill.gym.coach

import androidx.annotation.StringRes
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.maxLengthTrim
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.Field
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.theme.largeText
import works.windmill.design.words.number
import works.windmill.gym.R

// So much that a long question and these words leave room for the answer, and how many times over it is still taken, for a
// person to shorten it.
private const val MOST_LETTERS = 2_000
private const val TAKEN_TIMES = 4

// What is said under the words stays in sight, however many there are.
private const val MOST_LINES = 5
private const val MOST_LARGE_LINES = 3

// Tells Windmill about an answer. It says what is sent before anything is, and the words stay where that did not come through.
@Composable
internal fun ReportDialog(
    words: TextFieldState,
    trouble: ReportTrouble?,
    isSending: Boolean,
    onSend: () -> Unit,
    onNo: () -> Unit,
) {
    val tooLongBy = words.text.length - MOST_LETTERS
    val state = when {
        isSending -> ButtonState.Working
        tooLongBy > 0 -> ButtonState.Disabled
        else -> ButtonState.Enabled
    }
    val fault = when {
        isSending -> null
        tooLongBy > 0 -> stringResource(R.string.question_too_long, number(tooLongBy), number(MOST_LETTERS))
        else -> trouble?.let { stringResource(it.words) }
    }

    Dialog(
        stringResource(R.string.report_this_answer),
        yes = Answer(stringResource(R.string.send), state = state, act = onSend),
        onNo = onNo,
        text = stringResource(R.string.what_a_report_holds),
        no = stringResource(Design.string.cancel),
    ) {
        Field(
            words,
            stringResource(R.string.what_is_wrong),
            error = fault,
            severalLines = true,
            mostLines = if (largeText) MOST_LARGE_LINES else MOST_LINES,
            inputTransformation = InputTransformation.maxLengthTrim(MOST_LETTERS * TAKEN_TIMES),
        )
    }
}

@get:StringRes
internal val ReportTrouble.words: Int
    get() = when (this) {
        ReportTrouble.NoConnection -> R.string.report_needs_a_connection
        ReportTrouble.NotTaken -> R.string.report_not_sent
    }
