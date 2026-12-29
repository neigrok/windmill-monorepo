package works.windmill.app.probe

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.lifecycleScope
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import works.windmill.core.AiFeature

// The chat of the probe's Coach as it stands on the disk, for whoever uses the phone without an account. Opened with `asks`, it sends that question first.
class TurnActivity : ComponentActivity() {
    private var shown by mutableStateOf(emptyList<String>())

    // How far the question came, for whoever drives this page.
    private var asked: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            Column(Modifier.safeDrawingPadding()) {
                shown.forEach { Text(it) }
            }
        }

        val app = application as ProbeApplication
        lifecycleScope.launch {
            val coach = app.coach(account = null)
            intent.getStringExtra("asks")?.takeIf { savedInstanceState == null }?.let { question ->
                val isOn = app.aiAnswers.turn(AiFeature.COACH, isOn = true)
                app.coachTurns.finish()
                val isTyped = withContext(Dispatchers.IO) { coach.typeQuestion(question) }
                val isTaken = app.coachTurns.ask { device, account -> coach.ask(device, account) }
                asked = "Coach on: $isOn, typed: $isTyped, taken: $isTaken"
            }

            while (true) {
                val chat = withContext(Dispatchers.IO) { coach.chat() }
                shown = listOfNotNull(asked, "Question: ${chat.question}", "Answer: ${chat.answer}", "It is ${chat.state}")
                delay(200.milliseconds)
            }
        }
    }
}
