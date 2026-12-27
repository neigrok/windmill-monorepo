package works.windmill.journal

import android.content.ComponentName
import android.text.Spannable
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.BaseInputConnection
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.WindowInsets
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.WindowInsetsCompat
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class JournalPageTest {
    private val yesterday = LocalDate.of(2026, 10, 3)
    private val tonight = LocalDate.of(2026, 10, 4)

    private val pages = object : Pages {
        override val maxBytes = 20

        override suspend fun save(day: LocalDate, words: String, over: String) = Saved.Made(words)
    }
    private val writing = Writing(DayPage(tonight, "Big task"), pages, CoroutineScope(Dispatchers.Main + SupervisorJob()))

    private class Given(private val pages: List<DayPage>) : EarlierPages {
        override val count = pages.size

        override fun page(at: Int) = pages[at]
    }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun onPage(
        earlier: List<DayPage> = listOf(DayPage(yesterday, "Small task")),
        steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit,
    ) = runAndroidComposeUiTest<ComponentActivity> {
        setContent {
            WindmillTheme(Palette.Journal) { JournalPage(writing, Given(earlier), activity!!.window) {} }
        }
        waitForIdle()
        steps()
    }

    private val AndroidComposeUiTest<ComponentActivity>.field: EditText
        get() = checkNotNull(edit(activity!!.window.decorView))

    // The handles of a selection stand in windows of their own, so the root is not one.
    private val AndroidComposeUiTest<ComponentActivity>.list get() = onNode(hasScrollToIndexAction())

    private fun edit(view: View): EditText? = when (view) {
        is EditText -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { edit(view.getChildAt(it)) }
        else -> null
    }

    @Test
    fun `a tap on empty ground writes at the end of tonight`() = onPage {
        runOnUiThread { field.setSelection(0) }
        list.performTouchInput { click(Offset(200f, 300f)) }
        waitForIdle()

        assertTrue(field.isFocused)
        assertEquals(8, field.selectionEnd)
    }

    @Test
    fun `Back ends the writing where the keyboard has not taken it, and leaves the page open`() = onPage {
        runOnUiThread { field.requestFocus() }
        waitForIdle()
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()

        assertFalse(field.isFocused)
        assertFalse(activity!!.isFinishing)
    }

    @Test
    fun `a tap on an earlier page's words writes nothing`() = onPage {
        onNodeWithText("Small task").performTouchInput { click() }
        waitForIdle()

        assertFalse(field.isFocused)
    }

    @Test
    fun `the first tap lets go of selected words, and the next one writes`() = onPage {
        onNodeWithText("Small task").performTouchInput { longClick(Offset(10f, 10f)) }
        waitForIdle()
        list.performTouchInput { click(Offset(200f, 300f)) }
        waitForIdle()
        assertFalse(field.isFocused)

        list.performTouchInput { click(Offset(200f, 300f)) }
        waitForIdle()
        assertTrue(field.isFocused)
    }

    @Test
    fun `while tonight is out of sight a tap writes nothing, and Write goes there`() {
        val earlier = (1L..40L).map { DayPage(yesterday.minusDays(41 - it), "Small task $it") }

        onPage(earlier) {
            list.performTouchInput {
                repeat(3) {
                    down(Offset(200f, 200f))
                    moveTo(Offset(200f, 700f))
                    up()
                }
            }
            waitForIdle()
            assertEquals(null, edit(activity!!.window.decorView))
            list.performTouchInput { click(Offset(408f, 300f)) }
            waitForIdle()
            assertEquals(null, edit(activity!!.window.decorView))

            onNodeWithContentDescription("Write").performClick()
            waitForIdle()
            assertTrue(field.isFocused)
        }
    }

    @Test
    fun `writing goes on after the phone is turned, on a screen too low for the place the list kept`() {
        val earlier = (1L..40L).map { DayPage(yesterday.minusDays(41 - it), "Small task $it") }
        var height = 839.dp

        runAndroidComposeUiTest<ComponentActivity> {
            val screen = StateRestorationTester(this)
            screen.setContent {
                WindmillTheme(Palette.Journal) {
                    Box(Modifier.height(height)) { JournalPage(writing, Given(earlier), activity!!.window) {} }
                }
            }
            onNodeWithContentDescription("Write").performClick()
            waitForIdle()
            runOnUiThread { field.setSelection(3) }

            height = 300.dp
            screen.emulateSaveAndRestore()
            waitForIdle()

            assertTrue(field.isFocused)
            assertEquals(3, field.selectionEnd)
        }
    }

    @Test
    fun `words from another phone do not wait for a word that was left unfinished`() = onPage {
        runOnUiThread {
            field.requestFocus()
            BaseInputConnection.setComposingSpans(field.text as Spannable)
            writing.typed("Big task", composing = true)
            writing.arrived(DayPage(tonight, "Big task done"))
        }
        waitForIdle()
        assertEquals("Big task", field.text.toString())

        runOnUiThread { field.clearFocus() }
        waitForIdle()
        assertEquals("Big task done", field.text.toString())
    }

    @Test
    fun `what is too long for a page leaves it as it was, and the person is told`() = onPage {
        runOnUiThread { field.text.replace(0, 3, "a".repeat(30)) }
        waitForIdle()

        assertEquals("Big task", field.text.toString())
        assertEquals("Big task", writing.words)
        onNodeWithText("That’s too long for one page, so nothing was added.").assertExists()
    }

    @Test
    fun `what is said stands between the line being written and the keyboard`() = runAndroidComposeUiTest<ComponentActivity> {
        val keyboard = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, 300))
            .build()
        setContent {
            DeviceConfigurationOverride(DeviceConfigurationOverride.WindowInsets(keyboard)) {
                WindmillTheme(Palette.Journal) {
                    JournalPage(writing, Given(listOf(DayPage(yesterday, "Small task"))), activity!!.window) {}
                }
            }
        }
        waitForIdle()
        runOnUiThread {
            field.requestFocus()
            field.text.replace(0, 3, "a".repeat(30))
        }
        waitForIdle()

        val said = onNodeWithText("That’s too long for one page, so nothing was added.").getUnclippedBoundsInRoot()
        val place = IntArray(2)
        field.getLocationInWindow(place)
        assertTrue("$said is under the keyboard", said.bottom <= 539.dp)
        assertTrue("$said covers the line at ${place[1]}", said.top >= (place[1] + field.height).dp)
    }

    @Test
    fun `words from another phone wait for the word being written, and the caret stays by its letter`() = onPage {
        runOnUiThread {
            field.setSelection(3)
            BaseInputConnection.setComposingSpans(field.text as Spannable)
            writing.typed("Big task", composing = true)
            writing.arrived(DayPage(tonight, "One Big task"))
        }
        waitForIdle()
        assertEquals("Big task", field.text.toString())

        runOnUiThread { BaseInputConnection.removeComposingSpans(field.text) }
        waitForIdle()
        assertEquals("One Big task", field.text.toString())
        assertEquals(7, field.selectionEnd)
    }
}
