package works.windmill.app

import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.core.AiAsk
import works.windmill.core.AiChoice
import works.windmill.core.AiUse
import works.windmill.shell.AiServicesAsk
import works.windmill.shell.AiServicesPage

// The switches are the account's, or this phone's while nobody is signed in.
@Composable
fun KeptAiServices(aiAnswers: AiAnswersKeeper, account: AccountKeeper, pages: Pages) {
    if (account.whose == null || account.hasLeft) return

    val scope = rememberCoroutineScope()
    var isUnkept by remember { mutableStateOf(false) }

    AiServicesPage(
        aiAnswers.answers,
        aiAnswers.refused,
        isUnkept,
        onTurn = { feature, isOn -> scope.launch { isUnkept = !aiAnswers.turn(feature, isOn) } },
        onBack = pages::back,
    )
}

// The question that `usage` waits for, while there is one. It stands until an answer to it is kept, and where the page under
// it waits too, Back leaves the app.
@Composable
fun KeptAiAsk(aiAnswers: AiAnswersKeeper, usage: AiUse, ask: AiAsk?, onAnswered: (AiChoice) -> Unit) {
    val activity = requireNotNull(LocalActivity.current)
    val scope = rememberCoroutineScope()
    var choosing by remember { mutableStateOf(Choosing.Not) }
    var asked by remember { mutableStateOf(ask) }
    LaunchedEffect(ask) {
        if (ask == null) return@LaunchedEffect

        asked = ask
        choosing = Choosing.Not
        aiAnswers.shown(ask)
    }

    // What was asked is still said as the sheet goes down.
    val said = asked ?: return
    AiServicesAsk(
        said.feature,
        isOpen = ask != null && choosing != Choosing.Kept,
        isUnkept = choosing == Choosing.Unkept,
        onAnswer = { choice ->
            if (choosing == Choosing.Not || choosing == Choosing.Unkept) {
                choosing = Choosing.UnderWay
                scope.launch {
                    val isKept = aiAnswers.choose(usage, said, choice)
                    choosing = if (isKept) Choosing.Kept else Choosing.Unkept
                    if (isKept) onAnswered(choice)
                }
            }
        },
        onLeave = ({ activity.moveTaskToBack(true); Unit }).takeIf { said.isBlocking },
    )
}

private enum class Choosing { Not, UnderWay, Unkept, Kept }
