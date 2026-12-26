package works.windmill.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import works.windmill.design.theme.Room
import works.windmill.design.theme.WindmillTheme

// What stands under the icon until the shell does: the library answers, and what that costs on this phone.
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            WindmillTheme(Room.Shell) {
                Surface(Modifier.fillMaxSize()) {
                    BridgePage()
                }
            }
        }
    }

    @Composable
    private fun BridgePage() {
        val figures = produceState<BridgeFigures?>(initialValue = null) {
            value = withContext(Dispatchers.Default) { BridgeFigures.measure(applicationInfo) }
        }

        Column(Modifier.safeDrawingPadding()) {
            Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineMedium)
            figures.value?.lines()?.forEach { line -> Text(line) }
        }
    }
}
