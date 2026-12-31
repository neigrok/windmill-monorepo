package works.windmill.journal

import android.content.ClipboardManager
import android.content.ComponentName
import android.text.Spannable
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsetsAnimation
import android.view.inputmethod.BaseInputConnection
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.StateRestorationTester
import androidx.compose.ui.test.WindowInsets
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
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

    private var keepsPages = false
    private var refusedDays by mutableStateOf(emptySet<LocalDate>())
    private var onReadAgain by mutableStateOf<(() -> Unit)?>(null)
    private var notesShown = 0
    private val felt = mutableListOf<HapticFeedbackType>()
    private var saved: (String) -> Saved = Saved::Made
    private val pages = object : Pages {
        override val maxBytes = 20

        override suspend fun save(day: LocalDate, words: String, over: String) = saved(words)

        override suspend fun delete(day: LocalDate): Boolean {
            if (keepsPages) return false

            shown = shown.filter { it.day != day }
            return true
        }
    }
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val writing = writing("Big task")
    private val deletion = Deletion(pages, scope)
    private val lookingBack = LookingBack(PlayedEchoes(), scope)
    private var shown by mutableStateOf(listOf(DayPage(yesterday, "Small task")))

    private fun writing(words: String, isFirstOpen: Boolean = false) =
        Writing(Tonight(DayPage(tonight, words), offersHint = true, isFirstOpen, showsNote = isFirstOpen), pages, scope)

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
        earlier: List<DayPage> = shown,
        writing: Writing = this.writing,
        onKeep: (() -> Unit)? = null,
        steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit,
    ) = runAndroidComposeUiTest<ComponentActivity> {
        shown = earlier
        setContent {
            CompositionLocalProvider(LocalHapticFeedback provides Touches()) {
                WindmillTheme(Palette.Journal) {
                    JournalPage(
                        writing, deletion, Given(shown), lookingBack, activity!!.window, refusedDays, onKeep,
                        onNoteShown = { notesShown++ }, onReadAgain = onReadAgain,
                    ) {}
                }
            }
        }
        waitForIdle()
        steps()
    }

    private inner class Touches : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt += hapticFeedbackType
        }
    }

    private val AndroidComposeUiTest<ComponentActivity>.field: EditText
        get() = checkNotNull(edit(activity!!.window.decorView))

    // The handles of a selection stand in windows of their own, so the root is not one.
    private val AndroidComposeUiTest<ComponentActivity>.list get() = onNode(hasScrollToIndexAction())

    private fun keyboard(height: Int) = WindowInsetsCompat.Builder()
        .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, height))
        .build()

    private fun AndroidComposeUiTest<ComponentActivity>.keyboardJumps(height: Int) {
        runOnUiThread { ViewCompat.dispatchApplyWindowInsets(activity!!.window.decorView, keyboard(height)) }
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.keyboardGlides(height: Int) {
        val window = activity!!.window.decorView
        val glide = WindowInsetsAnimation(WindowInsetsCompat.Type.ime(), null, 250)

        runOnUiThread { window.dispatchWindowInsetsAnimationPrepare(glide) }
        keyboardJumps(height)
        runOnUiThread { window.dispatchWindowInsetsAnimationEnd(glide) }
        waitForIdle()
    }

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
    fun `the offer of an account waits while the page is written on`() {
        var asked = 0
        onPage(onKeep = { asked++ }) {
            val offer = onNode(hasText("Keep\u00A0it", substring = true))
            offer.performClick()
            assertEquals(1, asked)

            runOnUiThread { field.requestFocus() }
            waitForIdle()
            offer.assertDoesNotExist()
        }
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
    fun `a keyboard Android takes at one stroke leaves the writing alone, and one that a person lowers ends it`() = onPage {
        val kept = mutableListOf<String>()
        saved = { words ->
            kept += words
            Saved.Made(words)
        }

        runOnUiThread { field.requestFocus() }
        keyboardGlides(300)
        mainClock.advanceTimeBy(2_000)
        keyboardJumps(0)
        assertTrue(field.isFocused)

        keyboardGlides(300)
        runOnUiThread { field.text.append("s") }
        assertTrue(field.isFocused)

        keyboardGlides(0)
        assertFalse(field.isFocused)
        assertEquals(listOf("Big tasks"), kept)
    }

    @Test
    fun `a keyboard that leaves for another app does not end the writing`() = runAndroidComposeUiTest<ComponentActivity> {
        val screen = object : WindowInfo {
            override var isWindowFocused by mutableStateOf(true)
        }
        setContent {
            CompositionLocalProvider(LocalWindowInfo provides screen) {
                WindmillTheme(Palette.Journal) { JournalPage(writing, deletion, Given(shown), lookingBack, activity!!.window) {} }
            }
        }
        waitForIdle()

        runOnUiThread { field.requestFocus() }
        keyboardGlides(300)
        screen.isWindowFocused = false
        keyboardGlides(0)
        assertTrue(field.isFocused)

        screen.isWindowFocused = true
        keyboardGlides(300)
        keyboardGlides(0)
        assertFalse(field.isFocused)
    }

    @Test
    fun `a page that is pulled down onto the keyboard ends the writing, and one that is only read back does not`() = onPage {
        runOnUiThread { field.requestFocus() }
        keyboardGlides(300)
        val foot = list.fetchSemanticsNode().size.height.toFloat()

        list.performTouchInput { swipeDown(startY = foot / 2, endY = foot - 10) }
        waitForIdle()
        assertTrue(field.isFocused)

        list.performTouchInput { swipeDown(startY = foot / 2, endY = foot + 100) }
        waitForIdle()
        assertFalse(field.isFocused)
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
                    Box(Modifier.height(height)) { JournalPage(writing, deletion, Given(earlier), lookingBack, activity!!.window) {} }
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
        setContent {
            DeviceConfigurationOverride(DeviceConfigurationOverride.WindowInsets(keyboard(300))) {
                WindmillTheme(Palette.Journal) {
                    JournalPage(writing, deletion, Given(shown), lookingBack, activity!!.window) {}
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

    @Test
    fun `a press just over an earlier page's date opens its menu, and Copy takes the page's words`() = onPage {
        val date = onNodeWithText("SAT 3 OCT")
        date.performTouchInput { click(Offset(10f, -12f)) }
        onNodeWithText("Copy").performClick()
        waitForIdle()

        val clipboard = activity!!.getSystemService(ClipboardManager::class.java)
        assertEquals("Small task", clipboard.primaryClip?.getItemAt(0)?.text.toString())
        onNodeWithText("Copy").assertDoesNotExist()
        assertFalse(field.isFocused)
    }

    @Test
    fun `a page is deleted only once the question is answered, which names the year when it is not this one`() {
        val lastYear = DayPage(LocalDate.of(2025, 12, 31), "Old task")

        onPage(listOf(lastYear) + shown) {
            onNodeWithText("WED 31 DEC").performTouchInput { longClick() }
            onNodeWithText("Delete page").performClick()
            onNodeWithText("Delete December 31, 2025?").assertExists()
            onNodeWithText("Cancel").performClick()
            waitForIdle()
            assertEquals(listOf("Old task", "Small task"), shown.map(DayPage::words))

            onNodeWithText("SAT 3 OCT").performTouchInput { longClick() }
            onNodeWithText("Delete page").performClick()
            onNodeWithText("Delete October 3?").assertExists()
            onNodeWithText("Delete page").performClick()
            waitForIdle()
            assertEquals(listOf("Old task"), shown.map(DayPage::words))
            onNodeWithText("Small task").assertDoesNotExist()
        }
    }

    @Test
    fun `TalkBack hears an earlier day in full and that it is read only, and deletes it from there`() = onPage {
        val date = onNodeWithContentDescription("October 3, 2026, read only")
        date.performCustomAccessibilityActionWithLabel("Delete page")
        waitForIdle()

        assertEquals(yesterday, deletion.asked)
    }

    @Test
    fun `TalkBack has a name for tonight's page, beside its words and in the place of them`() = onPage {
        fun told() = field.createAccessibilityNodeInfo().let { Triple(it.text.toString(), it.hintText.toString(), it.isShowingHintText) }
        assertEquals(Triple("Big task", "Today’s page", false), told())

        runOnUiThread { field.text.clear() }
        waitForIdle()
        assertEquals("Start anywhere." to Triple("Today’s page", "Today’s page", true), field.hint?.toString() to told())
    }

    @Test
    fun `a page that could not be deleted is said under the last line until it is closed`() {
        val earlier = (1L..40L).map { DayPage(yesterday.minusDays(40 - it), "Small task $it") }
        keepsPages = true

        onPage(earlier) {
            runOnUiThread {
                deletion.ask(yesterday)
                deletion.confirm()
            }
            waitForIdle()

            val said = onNodeWithText("Couldn’t delete the page. Try again.").getUnclippedBoundsInRoot()
            val place = IntArray(2)
            field.getLocationInWindow(place)
            assertTrue("$said covers the line at ${place[1]}", said.top >= (place[1] + field.height).dp)

            onNodeWithContentDescription("Dismiss").performClick()
            waitForIdle()
            assertFalse(deletion.hasFailed)
        }
    }

    @Test
    fun `what is too long is said even where another sentence stands`() = onPage {
        keepsPages = true
        runOnUiThread {
            deletion.ask(yesterday)
            deletion.confirm()
        }
        waitForIdle()

        runOnUiThread { field.text.replace(0, 3, "a".repeat(30)) }
        waitForIdle()
        onNodeWithText("That’s too long for one page, so nothing was added.").assertExists()
    }

    @Test
    fun `on a first open the page says how to begin, and the first tap writes and lifts the note`() {
        val first = writing("", isFirstOpen = true)

        onPage(earlier = emptyList(), first) {
            assertEquals("Start anywhere.", field.hint.toString())
            assertEquals(Writing.FirstOpen.NoteStands, first.firstOpen)
            assertEquals(1, notesShown)

            list.performTouchInput { click(Offset(200f, 300f)) }
            waitForIdle()
            assertTrue(field.isFocused)
            assertEquals(Writing.FirstOpen.Written, first.firstOpen)
            assertEquals(1, notesShown)
        }
    }

    @Test
    fun `a note that the window is too low for was not shown`() {
        RuntimeEnvironment.setQualifiers("en-w712dp-h320dp-land-mdpi")

        onPage(earlier = emptyList(), writing("", isFirstOpen = true)) { assertEquals(0, notesShown) }
    }

    @Test
    fun `the first page of a journal is felt once, as it is kept`() {
        fun write(first: Writing, words: String) {
            first.typed(words, composing = false)
            first.save()
        }

        val first = writing("", isFirstOpen = true)
        onPage(earlier = emptyList(), first) {
            runOnUiThread { write(first, " ") }
            waitForIdle()
            assertEquals(emptyList<HapticFeedbackType>(), felt)

            runOnUiThread { write(first, "Big task") }
            waitForIdle()
            runOnUiThread { write(first, "Big task, done") }
            waitForIdle()
            assertEquals(listOf(HapticFeedbackType.Confirm), felt)
        }

        onPage(writing = first) { assertEquals(listOf(HapticFeedbackType.Confirm), felt) }
        onPage {
            runOnUiThread { write(writing, "Small task") }
            waitForIdle()
            assertEquals(listOf(HapticFeedbackType.Confirm), felt)
        }
    }

    @Test
    fun `a note that comes later leaves the first line where a finger may be on its way to it`() {
        val first = Tonight(DayPage(tonight, ""), offersHint = true, isFirstOpen = true, showsNote = true)

        for (window in listOf("en-w412dp-h839dp-mdpi", "en-w360dp-h724dp-mdpi")) {
            RuntimeEnvironment.setQualifiers(window)
            val page = Writing(first.copy(offersHint = false, isFirstOpen = false, showsNote = false), pages, scope)

            onPage(earlier = emptyList(), page) {
                val place = { IntArray(2).also(field::getLocationInWindow).toList() }
                val opened = place()

                runOnUiThread { page.invited(first) }
                waitForIdle()
                assertEquals("Start anywhere.", field.hint.toString())
                assertEquals(Writing.FirstOpen.NoteStands, page.firstOpen)
                assertEquals(window, opened, place())
            }
        }
    }

    @Test
    fun `a page that could not be saved says so under its words until another try keeps them`() = onPage {
        val sentence = "This page couldn’t be saved. Your writing stays in the editor."
        saved = { Saved.NotWritten }
        runOnUiThread {
            field.append(", done")
            writing.save()
        }
        waitForIdle()
        onNodeWithText(sentence).assertIsDisplayed()

        onNodeWithText("Try again").performClick()
        waitForIdle()
        onNodeWithText(sentence).assertIsDisplayed()
        assertEquals("Big task, done", field.text.toString())

        saved = Saved::Made
        onNodeWithText("Try again").performClick()
        waitForIdle()
        onNodeWithText(sentence).assertDoesNotExist()
        assertEquals("Big task, done", field.text.toString())
    }

    @Test
    fun `a page that is full asks to be shortened, and offers no try that would change nothing`() = onPage {
        saved = { Saved.Full }
        runOnUiThread {
            field.append(", done")
            writing.save()
        }
        waitForIdle()

        onNodeWithText("This page is full. Shorten it to save what you typed.").assertIsDisplayed()
        onNodeWithText("Try again").assertDoesNotExist()
        assertEquals("Big task, done", field.text.toString())
    }

    @Test
    fun `words that the account refused are said to be on this phone, unless the page itself could not be saved`() = onPage {
        val sentence = "Your writing is still on this phone. This page hasn’t been backed up."
        onNodeWithText(sentence).assertDoesNotExist()
        refusedDays = setOf(tonight)
        waitForIdle()
        onNodeWithText(sentence).assertIsDisplayed()
        onNodeWithText("Try again").assertDoesNotExist()

        saved = { Saved.NotWritten }
        runOnUiThread {
            field.append(", done")
            writing.save()
        }
        waitForIdle()
        onNodeWithText(sentence).assertDoesNotExist()
        onNodeWithText("This page couldn’t be saved. Your writing stays in the editor.").assertIsDisplayed()

        saved = Saved::Made
        refusedDays = emptySet()
        onNodeWithText("Try again").performClick()
        waitForIdle()
        onNodeWithText(sentence).assertDoesNotExist()
    }

    @Test
    fun `a journal that could not be read again says so until it is, unless the page itself could not be saved`() = onPage {
        val sentence = "Couldn’t read the journal. Your current writing is kept here; try again."
        var asked = 0
        refusedDays = setOf(tonight)
        onReadAgain = { asked++ }
        waitForIdle()
        onNodeWithText(sentence).assertIsDisplayed()
        onNodeWithText("Try again").performClick()
        assertEquals(1, asked)

        saved = { Saved.NotWritten }
        runOnUiThread {
            field.append(", done")
            writing.save()
        }
        waitForIdle()
        onNodeWithText(sentence).assertDoesNotExist()
        onNodeWithText("This page couldn’t be saved. Your writing stays in the editor.").assertIsDisplayed()

        saved = Saved::Made
        onReadAgain = null
        onNodeWithText("Try again").performClick()
        waitForIdle()
        onNodeWithText("Your writing is still on this phone. This page hasn’t been backed up.").assertIsDisplayed()
        assertEquals(1, asked)
    }

    @Test
    fun `an earlier day whose words the account refused says so under its own words`() = onPage(
        earlier = listOf(DayPage(yesterday.minusDays(1), "Original task"), DayPage(yesterday, "Small task")),
    ) {
        val sentence = "Your writing is still on this phone. This page hasn’t been backed up."
        refusedDays = setOf(yesterday.minusDays(1))
        waitForIdle()

        val tops = listOf("Original task", sentence, "Small task").map { onNodeWithText(it).getUnclippedBoundsInRoot().top }
        assertEquals(tops.sorted(), tops)
        onNodeWithText("Try again").assertDoesNotExist()
    }

    @Test
    fun `whoever reads an earlier day is not moved to what is said under it`() = onPage(
        earlier = listOf(DayPage(yesterday, "Original task\n" + List(80) { "Small task" }.joinToString("\n"))),
    ) {
        list.performScrollToIndex(0)
        val before = onNodeWithText("Original task", substring = true).getUnclippedBoundsInRoot()

        refusedDays = setOf(yesterday)
        waitForIdle()
        onNodeWithText("Your writing is still on this phone. This page hasn’t been backed up.").assertIsNotDisplayed()
        assertEquals(before.top, onNodeWithText("Original task", substring = true).getUnclippedBoundsInRoot().top)
    }

    @Test
    fun `under a long page the failure comes into sight by itself`() {
        val writing = writing(List(80) { "Big task" }.joinToString("\n"))
        saved = { Saved.NotWritten }

        onPage(writing = writing) {
            list.performScrollToIndex(1)
            runOnUiThread {
                field.text.delete(0, 4)
                writing.save()
            }
            waitForIdle()

            onNodeWithText("Try again").assertIsDisplayed()
        }
    }
}
