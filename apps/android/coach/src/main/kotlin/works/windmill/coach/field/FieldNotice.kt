package works.windmill.coach.field

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachRefusal
import works.windmill.coach.CoachWords
import works.windmill.coach.R
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.theme.Space
import works.windmill.design.words.Dates
import works.windmill.design.words.number

// What stands in the way of a question, and the one thing that helps, where something does.
internal class FieldNotice(val words: String, val help: Help? = null) {
    class Help(val words: String, val act: () -> Unit)
}

// What the field may lead to: the conversation of an answer that is on its way, and the same question once more.
internal class NoticeActs(val onChat: (() -> Unit)?, val onSend: (() -> Unit)?)

// What a person can mend in the field comes first, then how their answer fares, and then what holds their next question up.
@Composable
internal fun fieldNotice(
    question: TypedQuestion,
    tooLongBy: Int,
    mostBytes: Int,
    calls: CoachCalls,
    acts: NoticeActs,
    words: CoachWords,
    dates: Dates,
): FieldNotice? {
    if (question.stands == TypedQuestion.Stands.Unread) {
        val again = FieldNotice.Help(stringResource(Design.string.try_again), question::readAgain)
        return FieldNotice(stringResource(R.string.question_not_read), again)
    }

    if (tooLongBy > 0) {
        return FieldNotice(stringResource(Design.string.too_long, number(tooLongBy), number(mostBytes)))
    }

    val fault = when (question.fault) {
        QuestionFault.NotKept -> R.string.question_not_kept
        QuestionFault.NoPhoto -> R.string.choose_supported_photo
        QuestionFault.NoApp -> R.string.no_app_for_that
        null -> null
    }
    if (fault != null) return FieldNotice(stringResource(fault))

    if (acts.onChat != null) {
        return FieldNotice(stringResource(R.string.answer_in_progress), FieldNotice.Help(stringResource(R.string.view_chat), acts.onChat))
    }

    if (calls.awaited?.isReconnecting == true) return FieldNotice(stringResource(R.string.reconnecting))
    if (calls.refusal != null) return calls.refusal.notice(calls, acts.onSend, words, dates)
    if (calls.isOffline && calls.awaited == null) return FieldNotice(stringResource(words.needsConnection))

    return null
}

@Composable
private fun CoachRefusal.notice(calls: CoachCalls, onSend: (() -> Unit)?, words: CoachWords, dates: Dates): FieldNotice {
    val signIn = calls.onSignIn?.let { FieldNotice.Help(stringResource(R.string.coach_sign_in), it) }
    val more = signIn ?: calls.onWindmillOne?.let { FieldNotice.Help(stringResource(R.string.get_windmill_one), it) }

    return when (why) {
        CoachRefusal.Why.AllowanceUsed -> FieldNotice(
            when {
                signIn != null -> stringResource(R.string.allowance_used_sign_in)
                until != null -> stringResource(R.string.allowance_used_until, dates.wholeMonth(until))
                else -> stringResource(R.string.allowance_used)
            },
            more,
        )
        CoachRefusal.Why.AllowanceHeld -> FieldNotice(stringResource(R.string.allowance_held), more)
        CoachRefusal.Why.AllowanceTooSmall -> FieldNotice(stringResource(R.string.allowance_too_small), more)
        CoachRefusal.Why.AllowanceLacksRoom -> FieldNotice(stringResource(R.string.allowance_lacks_room), more)
        CoachRefusal.Why.DayUsed, CoachRefusal.Why.MonthUsed -> {
            val used = stringResource(if (why == CoachRefusal.Why.DayUsed) R.string.shared_day_used else R.string.shared_month_used)
            FieldNotice(until?.let { stringResource(R.string.coach_comes_back_on, used, dates.wholeMonth(it)) } ?: used)
        }
        CoachRefusal.Why.PlacesTaken -> FieldNotice(stringResource(R.string.question_places_taken))
        CoachRefusal.Why.Busy -> FieldNotice(stringResource(R.string.ask_again_later))
        CoachRefusal.Why.SignIn -> FieldNotice(stringResource(words.needsSignIn), signIn)
        CoachRefusal.Why.Update ->
            FieldNotice(stringResource(R.string.update_to_ask), calls.onUpdate?.let { FieldNotice.Help(stringResource(R.string.get_coach_update), it) })
        CoachRefusal.Why.Offline ->
            FieldNotice(stringResource(R.string.no_connection_question_kept), onSend?.let { FieldNotice.Help(stringResource(Design.string.try_again), it) })
        CoachRefusal.Why.StillArriving -> FieldNotice(stringResource(words.stillArriving))
        CoachRefusal.Why.AnsweringInGym -> FieldNotice(stringResource(R.string.coach_answers_in_gym))
        CoachRefusal.Why.AnsweringInRoadmap -> FieldNotice(stringResource(R.string.coach_answers_in_roadmap))
        CoachRefusal.Why.DidNotAnswer -> FieldNotice(stringResource(R.string.coach_did_not_answer))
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
        Column(Modifier.verticalScroll(rememberScrollState()).padding(Space.side), Arrangement.spacedBy(Space.close), Alignment.End) {
            Text(notice.words, Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodyMedium)

            notice.help?.let { Button(it.words, it.act, size = ButtonSize.Small) }
        }
    }
}
