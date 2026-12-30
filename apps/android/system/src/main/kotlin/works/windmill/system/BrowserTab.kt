package works.windmill.system

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.browser.auth.AuthTabIntent
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first

// Why a walk through the browser came to nothing where nobody but us can mend it. The report's type is its word.
enum class TabFault(val word: String) {
    // The site's own file does not name this app, so the browser keeps the link to itself.
    AppNotNamed("tab.app_not_named"),
    NotChecked("tab.not_checked"),
}

// The phone's browser over the app. One with an Auth Tab checks that the way back is this app's and hands the link over itself. Any other makes a
// Custom Tab of the same words, and Android opens the link in the app. The way back is a page of the site whose services Apple's page was asked of.
class BrowserTab(private val services: String, private val tell: (TabFault) -> Unit) : BrowserWalk {
    private val site = checkNotNull(Uri.parse(services).host)
    private val opener = MutableStateFlow<ActivityResultLauncher<Intent>?>(null)

    // Said by each activity as it is made: Android gives an answer to whoever stands there by then, also to one that was made anew meanwhile.
    fun standOver(activity: ComponentActivity, hear: (link: String) -> Unit) {
        val opening = AuthTabIntent.registerActivityResultLauncher(activity) { take(it, hear) }
        opener.value = opening

        activity.lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) {
                    opener.compareAndSet(opening, null)
                }
            },
        )
    }

    override suspend fun open(path: String): Boolean {
        val opening = opener.filterNotNull().first()

        return try {
            AuthTabIntent.Builder().build().launch(opening, Uri.parse(services + path), site, WAY_BACK)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    // A tab that was closed says nothing, and neither does a Custom Tab, whose link comes by Android.
    private fun take(answer: AuthTabIntent.AuthResult, hear: (String) -> Unit) {
        when (answer.resultCode) {
            AuthTabIntent.RESULT_OK -> answer.resultUri?.let { hear(it.toString()) }
            AuthTabIntent.RESULT_VERIFICATION_FAILED -> fail(TabFault.AppNotNamed, hear)
            AuthTabIntent.RESULT_VERIFICATION_TIMED_OUT -> fail(TabFault.NotChecked, hear)
        }
    }

    // The person came back without the link, which is what the site's own word for a failure says too.
    private fun fail(fault: TabFault, hear: (String) -> Unit) {
        tell(fault)
        hear("$services$WAY_BACK?error=failed")
    }

    private companion object {
        const val WAY_BACK = "/signin/apple"
    }
}
