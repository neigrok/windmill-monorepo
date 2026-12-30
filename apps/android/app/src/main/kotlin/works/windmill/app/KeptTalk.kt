package works.windmill.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.talk.JournalTalk
import works.windmill.core.AiUse
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

// What Talk asks its person over the journal: the system's question for the microphone, and the one that turns Talk on.
@Composable
fun KeptTalk(talk: JournalTalk, aiAnswers: AiAnswersKeeper) {
    LifecycleEventEffect(Lifecycle.Event.ON_START) { talk.arrive() }

    val isQuestionOpen by talk.question.collectAsState()
    val microphone = rememberLauncherForActivityResult(RequestPermission(), talk::answerMicrophone)
    LaunchedEffect(isQuestionOpen) { if (talk.takeQuestion()) microphone.launch(Manifest.permission.RECORD_AUDIO) }

    WindmillTheme(Palette.Shell) { KeptAiAsk(aiAnswers, AiUse.PRESS_TALK, talk.ask) { talk.answered() } }
}

// Windmill's own page in the phone's settings, where the microphone is allowed again.
fun Context.openAppSettings() {
    val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri())
    startActivity(page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
