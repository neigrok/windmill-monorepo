package works.windmill.coach

import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.R
import works.windmill.coach.answer.words

// The question before an answer is reported, and what one must know of that and of a deleted conversation afterwards.
@Composable
fun OverTalk(place: TalkPlace<*>) {
    val pages = place.pages
    val work = place.work
    val scope = rememberCoroutineScope()

    ReportQuestion(place)

    val outcome = work.outcome
    val told = when (outcome) {
        is TalkWork.Outcome.Deleted -> stringResource(R.string.conversation_not_deleted).takeIf { !outcome.isGone }
        is TalkWork.Outcome.Reported -> outcome.told(isOpen = place.open.report?.answer == outcome.report.answer)
        is TalkWork.Outcome.Begun, null -> null
    }

    LaunchedEffect(outcome) {
        when (outcome) {
            // Whoever went on to another field stays there.
            is TalkWork.Outcome.Begun -> if (outcome.field == place.field) pages.turn { begun(outcome.conversation) }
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
