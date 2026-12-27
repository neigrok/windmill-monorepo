package works.windmill.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.WindowCompat

// The one activity. Android may end it with the whole app, and gives its pages back when a person returns.
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)

        // The activity's own call of this name would lay a veil under the phone's three buttons, and set the clock anew
        // at every change of light.
        WindowCompat.enableEdgeToEdge(window)

        setContent {
            Windmill(rememberSaveable(saver = Pages.Saver) { Pages(Page.Introduction) }) { menu ->
                KeptJournal((application as WindmillApplication).journal, window, menu)
            }
        }
    }
}
