package works.windmill.shell

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog

// A service takes only a newer app. Nothing on the phone waits for the answer, and Back goes on without it.
@Composable
fun UpdateQuestion(isSignedIn: Boolean, onUpdate: () -> Unit, onKeep: () -> Unit) {
    Dialog(
        title = stringResource(R.string.update_required),
        yes = Answer(stringResource(R.string.get_update), act = onUpdate),
        onNo = onKeep,
        text = stringResource(if (isSignedIn) R.string.update_to_sync else R.string.update_to_sign_in),
        no = stringResource(R.string.keep_working_here),
    )
}
