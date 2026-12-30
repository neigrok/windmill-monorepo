package works.windmill.journal

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog

// The end of an earlier page, which is asked for once and is final. It outlives the screen, as Writing does.
class Deletion(private val pages: Pages, private val scope: CoroutineScope) {
    // The day that the person is asked about.
    var asked by mutableStateOf<LocalDate?>(null)
        private set

    // The last page asked for still stands, and the person has not closed the sentence that says so.
    var hasFailed by mutableStateOf(false)
        private set

    fun ask(day: LocalDate) {
        hasFailed = false
        asked = day
    }

    fun cancel() {
        asked = null
    }

    fun confirm() {
        val day = asked ?: return
        asked = null

        scope.launch { hasFailed = !pages.delete(day) }
    }

    fun acknowledge() {
        hasFailed = false
    }
}

@Composable
fun DeletionQuestion(deletion: Deletion, tonight: LocalDate) {
    val day = deletion.asked ?: return

    Dialog(
        title = stringResource(R.string.delete_page_question, day.inYear(tonight.year)),
        yes = Answer(stringResource(R.string.delete_page), destroys = true, act = deletion::confirm),
        onNo = deletion::cancel,
        text = stringResource(Design.string.cannot_undo_this),
        no = stringResource(Design.string.cancel),
    )
}
