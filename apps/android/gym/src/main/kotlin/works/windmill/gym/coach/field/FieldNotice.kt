package works.windmill.gym.coach.field

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.CoachCalls
import works.windmill.gym.coach.CoachRefusal
import works.windmill.gym.log.LogDates
import works.windmill.gym.routines.Numbers

// What stands in the way of a question, and the one thing that helps, where something does.
internal class FieldNotice(val words: String, val help: String? = null, val onHelp: (() -> Unit)? = null)

// What a person can mend in the field comes first, and then why the last question was not taken.
@Composable
internal fun fieldNotice(question: TypedQuestion, tooLongBy: Int, mostBytes: Int, calls: CoachCalls, dates: LogDates, numbers: Numbers): FieldNotice? {
    if (question.stands == TypedQuestion.Stands.Unread) {
        return FieldNotice(stringResource(R.string.question_not_read), stringResource(Design.string.try_again), question::readAgain)
    }

    if (tooLongBy > 0) {
        return FieldNotice(stringResource(R.string.question_too_long, numbers.volume(tooLongBy.toDouble()), numbers.volume(mostBytes.toDouble())))
    }

    val fault = when (question.fault) {
        QuestionFault.NotKept -> R.string.question_not_kept
        QuestionFault.NoPhoto -> R.string.choose_supported_photo
        QuestionFault.NoApp -> R.string.no_app_for_that
        null -> null
    }
    if (fault != null) return FieldNotice(stringResource(fault))

    return calls.refusal?.notice(calls, dates)
}

@Composable
private fun CoachRefusal.notice(calls: CoachCalls, dates: LogDates): FieldNotice = when (this) {
    is CoachRefusal.AllowanceUsed -> {
        val words = until?.let { stringResource(R.string.allowance_used_until, dates.wholeMonth(it)) } ?: stringResource(R.string.allowance_used)

        when {
            calls.onSignIn != null ->
                FieldNotice(stringResource(R.string.allowance_used_sign_in), stringResource(R.string.coach_sign_in), calls.onSignIn)
            calls.onWindmillOne != null -> FieldNotice(words, stringResource(R.string.get_windmill_one), calls.onWindmillOne)
            else -> FieldNotice(words)
        }
    }
}

@Composable
internal fun NoticeCard(notice: FieldNotice) {
    val colours = MaterialTheme.colorScheme

    Surface(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        MaterialTheme.shapes.large,
        colours.surfaceContainerLow,
        colours.onSurface,
    ) {
        Column(Modifier.padding(Space.side), Arrangement.spacedBy(Space.close), Alignment.End) {
            Text(notice.words, Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodyMedium)

            if (notice.help != null && notice.onHelp != null) Button(notice.help, notice.onHelp, size = ButtonSize.Small)
        }
    }
}
