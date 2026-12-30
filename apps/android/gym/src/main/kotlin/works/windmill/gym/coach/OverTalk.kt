package works.windmill.gym.coach

import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.gym.R
import works.windmill.gym.coach.answer.words
import works.windmill.gym.coach.notes.told
import works.windmill.gym.coach.proposal.words
import works.windmill.gym.workout.words

// The questions before a conversation is deleted and an answer reported, and what one must know of either afterwards.
@Composable
fun OverTalk(place: TalkPlace<*>) {
    val pages = place.pages
    val work = place.work
    val scope = rememberCoroutineScope()

    place.open.deleting?.let { conversation ->
        Dialog(
            stringResource(R.string.delete_conversation_question),
            yes = Answer(stringResource(R.string.delete_conversation), destroys = true) {
                pages.turn { copy(deleting = null) }
                work.delete(conversation)
            },
            onNo = { pages.turn { copy(deleting = null) } },
            text = stringResource(R.string.cannot_undo_this),
            no = stringResource(R.string.cancel_deletion),
        )
    }

    ReportQuestion(place)

    val outcome = work.outcome
    val told = when (outcome) {
        is TalkWork.Outcome.Deleted -> stringResource(R.string.conversation_not_deleted).takeIf { !outcome.isGone }
        is TalkWork.Outcome.Reported -> outcome.told(isOpen = place.open.report?.answer == outcome.report.answer)
        is TalkWork.Outcome.Begun, null -> null
    }

    LaunchedEffect(outcome) {
        when (outcome) {
            is TalkWork.Outcome.Begun -> pages.turn { begun(outcome.conversation) }
            is TalkWork.Outcome.Reported -> pages.turn { reported(outcome.report.answer, outcome.trouble) }
            is TalkWork.Outcome.Deleted -> Unit
            null -> return@LaunchedEffect
        }

        // What was said of an earlier try is no longer so, except of another conversation.
        val isSilent = outcome is TalkWork.Outcome.Deleted && outcome.isGone
        if (!isSilent) place.snacks.currentSnackbarData?.dismiss()

        if (told != null) scope.launch { place.snacks.showSnackbar(told, duration = SnackbarDuration.Long) }
        work.take(outcome)
    }
}

// What a person adds to a report stays with it for as long as it is open, through a turn of the phone too.
@Composable
private fun ReportQuestion(place: TalkPlace<*>) {
    val report = place.open.report ?: return
    val conversation = place.open.conversation ?: return
    val onReport = place.calls.onReport ?: return

    key(report.answer) {
        val words = rememberTextFieldState()

        ReportDialog(
            words,
            report.trouble,
            place.work.isReporting,
            onSend = { place.work.report(AnswerReport(conversation, report.answer, words.text.toString()), onReport) },
            onNo = { place.pages.turn { copy(report = null) } },
        )
    }
}

// Where its question still stands, that says itself what went wrong.
@Composable
private fun TalkWork.Outcome.Reported.told(isOpen: Boolean): String? = when (trouble) {
    null -> stringResource(R.string.report_taken)
    ReportTrouble.NoConnection, ReportTrouble.NotTaken -> stringResource(trouble.words).takeIf { !isOpen }
}
