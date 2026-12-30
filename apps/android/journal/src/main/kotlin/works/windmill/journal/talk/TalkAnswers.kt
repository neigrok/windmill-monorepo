package works.windmill.journal.talk

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.LocalDate
import works.windmill.core.TalkAnswer
import works.windmill.core.TalkFeel
import works.windmill.core.TalkSentence
import works.windmill.design.words.rememberDates
import works.windmill.journal.R

// What Talk answers its person with, beside what it draws: a question in its own place, a sentence that stays until it is
// read, and what a hand feels. A question waits for the finger to lift, since it covers what the finger holds.
@Composable
internal fun TalkAnswers(talk: Talk, finger: TalkFinger, said: SnackbarHostState, today: LocalDate) {
    val answer = talk.shown.answer
    val isTouched = finger.stand != TalkFinger.Stand.Away
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(talk, haptics) { talk.feels.collect { haptics.performHapticFeedback(it.asFelt) } }

    when (answer) {
        TalkAnswer.AsksToSignIn -> Asks(TalkDoor.SignIn, talk, isTouched)
        TalkAnswer.AsksToTurnOn -> Asks(TalkDoor.TurnOn, talk, isTouched)
        TalkAnswer.Added -> SaysAdded()
        is TalkAnswer.Says -> Says(answer.sentence, talk, said, today)
        null -> Unit
    }
}

@Composable
private fun Asks(door: TalkDoor, talk: Talk, isTouched: Boolean) {
    LaunchedEffect(isTouched) {
        if (isTouched) return@LaunchedEffect

        talk.open(door)
        talk.dismiss()
    }
}

@Composable
private fun Says(sentence: TalkSentence, talk: Talk, said: SnackbarHostState, today: LocalDate) {
    val words = words(sentence, today)
    val act = Acts[sentence]
    val label = act?.let { stringResource(it.words) }

    LaunchedEffect(sentence, words) {
        val left = said.showSnackbar(words, label, withDismissAction = true, duration = SnackbarDuration.Indefinite)
        if (left == SnackbarResult.ActionPerformed && act != null) talk.open(act.door)
        talk.dismiss()
    }
}

private class Act(@StringRes val words: Int, val door: TalkDoor)

private val Acts = mapOf(
    TalkSentence.NeedsUpdate to Act(R.string.update, TalkDoor.Update),
    TalkSentence.MicrophoneOff to Act(R.string.open_settings, TalkDoor.Settings),
)

// The light on the page says it to everybody else.
@Composable
private fun SaysAdded() {
    val added = stringResource(R.string.added_to_today)

    Box(
        Modifier.size(1.dp).semantics {
            contentDescription = added
            liveRegion = LiveRegionMode.Polite
        },
    )
}

@Composable
private fun words(sentence: TalkSentence, today: LocalDate): String {
    val until = (sentence as? TalkSentence.AllowanceUsed)?.returnsAtMs
    if (until != null) {
        val dates = rememberDates(today)
        val day = dates.day(Instant.ofEpochMilli(until.toLong()))
        return stringResource(R.string.talk_allowance_used_until, dates.wholeMonth(day))
    }

    return stringResource(
        when (sentence) {
            TalkSentence.NeedsConnection -> R.string.talk_needs_connection
            TalkSentence.NeedsUpdate -> R.string.talk_needs_update
            TalkSentence.PartOfWindmillOne -> R.string.talk_is_part
            TalkSentence.PeriodUnpaid -> R.string.talk_period_unpaid
            is TalkSentence.AllowanceUsed -> R.string.talk_allowance_used
            TalkSentence.MicrophoneOff -> R.string.microphone_off
            TalkSentence.OtherRequestRuns -> R.string.talk_other_request
            TalkSentence.Busy -> R.string.talk_busy
            TalkSentence.NotAvailable -> R.string.talk_not_available
            TalkSentence.PageIsFull -> R.string.talk_page_is_full
            TalkSentence.StartsAfterMidnight -> R.string.talk_after_midnight
            TalkSentence.LongestTake -> R.string.talk_ten_minutes
            TalkSentence.DayEnds -> R.string.talk_before_midnight
            TalkSentence.LeftWindmill -> R.string.talk_left_windmill
            TalkSentence.MicrophoneTaken -> R.string.microphone_taken
            TalkSentence.MicrophoneGone -> R.string.microphone_gone
            TalkSentence.MicrophoneLost -> R.string.microphone_lost
            TalkSentence.WordsDidNotFit -> R.string.talk_did_not_fit
            TalkSentence.NoWordsHeard -> R.string.talk_heard_no_words
            TalkSentence.ConnectionLost -> R.string.talk_connection_lost
            TalkSentence.Stopped -> R.string.talk_stopped
        },
    )
}

// The one that is felt as a held finger is says that the microphone is open.
private val TalkFeel.asFelt: HapticFeedbackType
    get() = when (this) {
        TalkFeel.PRESSED -> HapticFeedbackType.VirtualKey
        TalkFeel.MICROPHONE_OPENED -> HapticFeedbackType.LongPress
        TalkFeel.LOCKED -> HapticFeedbackType.ContextClick
        TalkFeel.PERSON_ENDED -> HapticFeedbackType.GestureEnd
        TalkFeel.ENDED_ITSELF -> HapticFeedbackType.Confirm
        TalkFeel.REFUSED -> HapticFeedbackType.Reject
    }
