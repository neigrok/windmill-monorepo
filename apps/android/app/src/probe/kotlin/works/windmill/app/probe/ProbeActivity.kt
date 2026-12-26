package works.windmill.app.probe

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.lifecycle.lifecycleScope
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import works.windmill.app.BridgeFigures
import works.windmill.app.WindmillApplication
import works.windmill.core.Probe

// Runs the products' shared cases on this phone's processor, times the calls a screen will make, and fails on demand.
class ProbeActivity : ComponentActivity() {
    private val shown = mutableStateOf("…")

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            Column(Modifier.safeDrawingPadding()) {
                Text(shown.value)
            }
        }

        when (val failure = intent.getStringExtra("fail")) {
            null -> report()
            "kotlin" -> error("a workout of Jane Doe's")
            "panic" -> Probe().use { it.fail().reports }.forEach((application as WindmillApplication).failures::send)
            "native" -> Probe().use(Probe::crash)
            else -> error("no way to fail goes by the name $failure")
        }
    }

    // To the folder that a program on the cable may read, whole or not at all.
    private fun hand(found: JSONObject) {
        val folder = getExternalFilesDir(null)
        val written = File(folder, "probe.part")
        written.writeText(found.toString())
        check(written.renameTo(File(folder, "probe.json"))) { "probe.json could not be written to $folder" }
    }

    private fun report() {
        lifecycleScope.launch {
            val found = withContext(Dispatchers.Default) {
                val bridge = BridgeFigures.measure(applicationInfo)
                Probe().use { probe -> ProbeReport.measure(probe, bridge) }
            }

            shown.value = found.toString(2)
            withContext(Dispatchers.IO) { hand(found) }
        }
    }
}
