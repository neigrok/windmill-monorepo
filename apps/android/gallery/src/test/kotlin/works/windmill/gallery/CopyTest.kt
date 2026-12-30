package works.windmill.gallery

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.acts.Button
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.over.rememberCopy
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.onAndroid

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class CopyTest {
    private val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)

    private class FullClipboard(private val held: Clipboard) : Clipboard by held {
        override suspend fun setClipEntry(clipEntry: ClipEntry?) = throw IllegalStateException("The clipboard is full")
    }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
    }

    private fun onPage(android: Int, isFull: Boolean = false, steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) =
        runAndroidComposeUiTest<ComponentActivity> {
            setContent {
                val own = LocalClipboard.current
                val taken = remember { if (isFull) FullClipboard(own) else own }

                CompositionLocalProvider(LocalClipboard provides taken) {
                    WindmillTheme(Palette.Shell) {
                        val said = remember { SnackbarHostState() }
                        val copy = rememberCopy(said)

                        Column {
                            Button("Take", onClick = { copy("Big task") })
                            SnackbarPlace(said)
                        }
                    }
                }
            }
            onAndroid(android) { steps() }
        }

    private fun copied() = clipboard.primaryClip?.getItemAt(0)?.text?.toString()

    @Test
    fun `below Android 13 the app says that something is copied, once for two taps`() = onPage(Build.VERSION_CODES.S_V2) {
        onNodeWithText("Take").performClick()
        onNodeWithText("Take").performClick()
        waitForIdle()
        assertEquals("Big task", copied())
        onAllNodesWithText("Copied").assertCountEquals(1)

        mainClock.advanceTimeBy(6_000)
        onNodeWithText("Copied").assertDoesNotExist()
    }

    @Test
    fun `from 13 on Android says it, and the app does not`() = onPage(Build.VERSION_CODES.TIRAMISU) {
        onNodeWithText("Take").performClick()
        waitForIdle()
        assertEquals("Big task", copied())
        onNodeWithText("Copied").assertDoesNotExist()
    }

    @Test
    fun `a copy that the clipboard refuses is not said to be one`() {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, "Old task"))

        onPage(Build.VERSION_CODES.S_V2, isFull = true) {
            onNodeWithText("Take").performClick()
            waitForIdle()
            assertEquals("Old task", copied())
            onNodeWithText("Copied").assertDoesNotExist()
        }
    }
}
