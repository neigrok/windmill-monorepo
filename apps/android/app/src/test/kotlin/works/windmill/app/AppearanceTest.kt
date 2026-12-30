package works.windmill.app

import android.app.UiModeManager
import androidx.annotation.StringRes
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import androidx.core.view.WindowCompat
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.R as Shell

// Colours are seen in the pictures. What Android draws around the app is not, so it is asked for here.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class AppearanceTest {
    private lateinit var phone: ActivityController<MainActivity>

    private fun words(@StringRes id: Int): String = RuntimeEnvironment.getApplication().getString(id)

    private fun ComposeUiTest.tap(@StringRes words: Int) {
        val named = hasText(words(words)) or hasContentDescription(words(words))
        onNode(named and hasClickAction()).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.choose(@StringRes appearance: Int) {
        tap(Shell.string.appearance)
        tap(appearance)
    }

    private fun ComposeUiTest.darkenThePhone() {
        RuntimeEnvironment.setQualifiers("+night")
        phone.configurationChange()
        waitForIdle()
    }

    // Whether the clock is dark, as on a light page, whether a veil lies under the phone's three buttons, and how light
    // Android has been told to draw the next splash.
    private fun ComposeUiTest.aroundTheApp(): List<Any> {
        waitForIdle()
        val window = phone.get().window
        val android = phone.get().getSystemService(UiModeManager::class.java)

        return listOf(
            WindowCompat.getInsetsController(window, window.decorView).isAppearanceLightStatusBars,
            window.isNavigationBarContrastEnforced,
            shadowOf(android).applicationNightMode,
        )
    }

    @Test
    fun `the clock and the next splash are as light as the app, whatever the phone turns to`() =
        runEmptyComposeUiTest {
            phone = Robolectric.buildActivity(MainActivity::class.java).setup()
            waitUntilSo { (phone.get().application as WindmillApplication).remembered.firstPage != null }
            assertEquals(listOf(true, false, UiModeManager.MODE_NIGHT_AUTO), aroundTheApp())

            tap(Shell.string.skip)
            tap(Shell.string.journal)
            tap(Shell.string.journal)
            tap(Shell.string.you)
            choose(Shell.string.dark)
            assertEquals(listOf(false, false, UiModeManager.MODE_NIGHT_YES), aroundTheApp())

            phone.recreate()
            assertEquals(listOf(false, false, UiModeManager.MODE_NIGHT_YES), aroundTheApp())

            choose(Shell.string.light)
            assertEquals(listOf(true, false, UiModeManager.MODE_NIGHT_NO), aroundTheApp())

            darkenThePhone()
            assertEquals(listOf(true, false, UiModeManager.MODE_NIGHT_NO), aroundTheApp())

            choose(Shell.string.system)
            assertEquals(listOf(false, false, UiModeManager.MODE_NIGHT_AUTO), aroundTheApp())

            phone.close()
        }
}
