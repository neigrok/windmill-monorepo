package works.windmill.gym.coach

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.acts.Field
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.gym.R

// Tells Windmill about an answer. It says what is sent before anything is, and the words stay where that needs a connection.
@Composable
internal fun ReportDialog(words: TextFieldState, needsConnection: Boolean, onSend: () -> Unit, onNo: () -> Unit) {
    Dialog(
        stringResource(R.string.report_this_answer),
        yes = Answer(stringResource(R.string.send), act = onSend),
        onNo = onNo,
        text = stringResource(R.string.what_a_report_holds),
        no = stringResource(R.string.cancel_deletion),
    ) {
        Field(
            words,
            stringResource(R.string.what_is_wrong),
            error = if (needsConnection) stringResource(R.string.report_needs_a_connection) else null,
            severalLines = true,
        )
    }
}
