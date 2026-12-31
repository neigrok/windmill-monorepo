package works.windmill.app

import android.view.Window
import androidx.activity.compose.ReportDrawnWhen
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.talk.JournalTalk
import works.windmill.core.AiAsk
import works.windmill.core.AiUse
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.JournalPage
import works.windmill.journal.JournalRoom
import works.windmill.journal.LookingBack
import works.windmill.shell.StoreShut

// The journal's page over what is kept. Until that is read the room's bar stands alone, and where it cannot be read the
// room says so. The page opens with the question about echoes, and waits for its answer. `asksToWrite` is a person who came
// from outside the app to write tonight.
@Composable
fun KeptJournal(
    journal: JournalKeeper,
    lookingBack: LookingBack,
    window: Window,
    onKeep: () -> Unit,
    aiAnswers: AiAnswersKeeper? = null,
    asksToWrite: Boolean = false,
    onAsked: () -> Unit = {},
    talk: JournalTalk? = null,
    menu: @Composable () -> Unit,
) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { journal.look() }
    ReportDrawnWhen { journal.open != null }

    val open = journal.open
    when {
        open != null -> {
            var ask by remember { mutableStateOf<AiAsk?>(null) }
            var isAskKnown by remember { mutableStateOf(false) }
            // Another account may hold the same answers and not have been asked, so each reading is looked at as it ends.
            // Where the phone cannot say what was answered, nothing is asked, and the page is not held up for long.
            LaunchedEffect(aiAnswers?.answers, aiAnswers?.isReading) {
                if (aiAnswers != null && aiAnswers.answers == null) delay(LongestSilence)

                ask = aiAnswers?.takeIf { it.answers != null }?.ask(AiUse.OPEN_JOURNAL)
                isAskKnown = true
            }

            JournalPage(
                open.writing,
                open.deletion,
                open.earlier,
                lookingBack,
                window,
                open.refusedDays,
                onKeep.takeIf { journal.offersKeep },
                isWaiting = ask != null,
                asksToWrite = asksToWrite && isAskKnown,
                onAsked,
                talk,
                menu,
            )
            if (aiAnswers != null) KeptJournalAsk(aiAnswers, ask, onAnswered = { ask = null })
            if (aiAnswers != null && talk != null) KeptTalk(talk, aiAnswers)
        }
        journal.isShut -> WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = journal::look, menu) }
        else -> JournalRoom(menu)
    }
}

// The person may have answered on another device, so the question waits a moment for the account's answers. It goes away
// where they come after it.
@Composable
private fun KeptJournalAsk(aiAnswers: AiAnswersKeeper, ask: AiAsk?, onAnswered: () -> Unit) {
    var isRaised by remember { mutableStateOf(false) }
    LaunchedEffect(ask) {
        if (ask != null) withTimeoutOrNull(LongestSilence) { snapshotFlow { aiAnswers.isReading }.first { !it } }
        isRaised = ask != null
    }

    WindmillTheme(Palette.Shell) { KeptAiAsk(aiAnswers, AiUse.OPEN_JOURNAL, ask.takeIf { isRaised }) { onAnswered() } }
}

private val LongestSilence = 3.seconds
