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
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import works.windmill.app.WindmillApplication
import works.windmill.core.Library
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
            "panic" -> probe().use { it.fail().reports }.forEach((application as WindmillApplication).failures::send)
            "native" -> probe().use(Probe::crash)
            else -> error("no way to fail goes by the name $failure")
        }
    }

    // The app is reading its stores by now, so this may be the library's first call or its second.
    private fun probe(): Probe {
        Library.load()
        return Probe()
    }

    // To the program on the cable, the way the failures go: on Android 11 it may not read a file of the app's.
    private fun hand(found: JSONObject, address: String) {
        val door = URL(address).openConnection() as HttpURLConnection
        door.doOutput = true
        door.outputStream.use { it.write(found.toString().toByteArray()) }

        check(door.responseCode == HttpURLConnection.HTTP_OK) { "$address answered ${door.responseCode}" }
    }

    private fun report() {
        lifecycleScope.launch {
            val found = withContext(Dispatchers.Default) {
                val bridge = BridgeFigures.measure(applicationContext)
                Probe().use { probe -> ProbeReport.measure(probe, bridge) }.put("sessions", SealTrial.run(applicationContext))
            }

            shown.value = found.toString(2)
            intent.getStringExtra("report")?.let { address -> withContext(Dispatchers.IO) { hand(found, address) } }
        }
    }
}
