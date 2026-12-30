package works.windmill.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.activity.ComponentActivity
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import works.windmill.system.BrowserTab
import works.windmill.system.TabFault

// What Android is asked for and what the app makes of its answer. The browser itself is no part of it.
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class BrowserTabTest {
    private val faults = mutableListOf<TabFault>()
    private val links = mutableListOf<String>()
    private val tab = BrowserTab("https://windmill.works", faults::add)

    // Whatever waits for what never comes ends here.
    private fun played(test: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(30.seconds) { test() } }

    private fun phone() = Robolectric.buildActivity(ComponentActivity::class.java).create().also { tab.standOver(it.get(), links::add) }.start().resume()

    @Test
    fun `a page opens in a tab that hands Apple's way back to this app alone`() = played {
        val activity = phone().get()
        assertEquals(true, tab.open("/v1/auth/apple/browser/start?challenge=abc"))

        val asked = shadowOf(activity).nextStartedActivityForResult.intent
        val told = checkNotNull(asked.extras)
        assertEquals("android.intent.action.VIEW https://windmill.works/v1/auth/apple/browser/start?challenge=abc", "${asked.action} ${asked.data}")
        assertEquals(
            mapOf("LAUNCH_AUTH_TAB" to true, "HTTPS_REDIRECT_HOST" to "windmill.works", "HTTPS_REDIRECT_PATH" to "/signin/apple"),
            told.keySet().filter { it.startsWith("androidx.browser.auth.extra.") }.associate { it.substringAfterLast('.') to told.get(it) },
        )
        // By this one, empty, a browser without such tabs knows a Custom Tab.
        assertEquals(true, told.containsKey("android.support.customtabs.extra.SESSION"))
    }

    @Test
    fun `a closed tab says nothing, and one that could not check the way back says that it failed, to the person and to us`() = played {
        val activity = phone().get()
        suspend fun answers(result: Int, link: String? = null) {
            tab.open("/v1/auth/apple/browser/start?challenge=abc")
            val asked = shadowOf(activity).nextStartedActivityForResult.intent
            shadowOf(activity).receiveResult(asked, result, link?.let { Intent().setData(Uri.parse(it)) })
        }

        answers(Activity.RESULT_CANCELED)
        assertEquals(emptyList<String>(), links)

        answers(Activity.RESULT_OK, "https://windmill.works/signin/apple?code=abc")
        answers(result = 2)
        answers(result = 3)
        val failed = "https://windmill.works/signin/apple?error=failed"
        assertEquals(listOf("https://windmill.works/signin/apple?code=abc", failed, failed), links)
        assertEquals(listOf(TabFault.AppNotNamed, TabFault.NotChecked), faults)
    }

    @Test
    fun `a phone without a browser opens none, and says so`() = played {
        phone()
        shadowOf(RuntimeEnvironment.getApplication()).checkActivities(true)

        assertEquals(false, tab.open("/v1/auth/apple/browser/start?challenge=abc"))
    }

    @Test
    fun `a page that is asked for between two activities opens over the second`() = played {
        phone().pause().stop().destroy()
        val opening = async { tab.open("/v1/auth/apple/browser/start?challenge=abc") }
        yield()
        assertEquals(false, opening.isCompleted)

        val activity = phone().get()
        assertEquals(true, opening.await())
        assertEquals(1, generateSequence { shadowOf(activity).nextStartedActivityForResult }.count())
    }
}
