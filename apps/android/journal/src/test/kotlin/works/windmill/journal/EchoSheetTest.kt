package works.windmill.journal

import android.content.ComponentName
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.over.SheetHeight
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class EchoSheetTest {
    private val tonight = LocalDate.of(2026, 10, 4)
    private val yesterday = LocalDate.of(2026, 10, 3)
    private val big = Echo(LocalDate.of(2026, 3, 14), "Big echo", 0..7, EchoOrigin.Typed, isUseful = false)
    private val small = Echo(LocalDate.of(2025, 8, 22), "Small echo", 0..9, EchoOrigin.Spoken, isUseful = false)
    private val service = PlayedEchoes(tonight to listOf(big, small), yesterday to listOf(big))
    private val scope = CoroutineScope(Dispatchers.Main + SupervisorJob())
    private val lookingBack = LookingBack(service, scope)
    private lateinit var inputModes: InputModeManager
    private val saved = mutableListOf<String>()

    private val pages = object : Pages {
        override val maxBytes = 1_000

        override suspend fun save(day: LocalDate, words: String, over: String): Saved {
            saved += words
            return Saved.Made(words)
        }

        override suspend fun delete(day: LocalDate) = true
    }

    private inner class UntilYesterday(private val words: List<String>) : EarlierPages {
        override val count = words.size

        override fun page(at: Int) = DayPage(tonight.minusDays(count - at.toLong()), words[at])
    }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun onPage(
        earlier: List<String> = listOf("Small task"),
        words: String = "Big task",
        steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit,
    ) = runAndroidComposeUiTest<ComponentActivity> {
        val writing = Writing(Tonight(DayPage(tonight, words), offersHint = true, isFirstOpen = false, showsNote = false), pages, scope)
        val deletion = Deletion(pages, scope)
        setContent {
            WindmillTheme(Palette.Journal) {
                JournalPage(writing, deletion, UntilYesterday(earlier), lookingBack, activity!!.window) {
                    inputModes = LocalInputModeManager.current
                }
            }
        }
        waitForIdle()
        steps()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.count(passages: Int): SemanticsNodeInteraction {
        val said = if (passages == 1) "1 passage you wrote before" else "$passages passages you wrote before"

        return onNode(hasContentDescription(said))
    }

    private fun AndroidComposeUiTest<ComponentActivity>.press(count: SemanticsNodeInteraction) {
        count.performClick()
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.pressBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    private val AndroidComposeUiTest<ComponentActivity>.field: EditText
        get() = checkNotNull(edit(activity!!.window.decorView))

    private fun edit(view: View): EditText? = when (view) {
        is EditText -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { edit(view.getChildAt(it)) }
        else -> null
    }

    @Test
    fun `the count opens the echoes under their page, new no longer, changes them for another page's, and closes them`() = onPage {
        service.arrivedOn = yesterday
        press(count(1))
        onNodeWithText("Small echo", substring = true).assertDoesNotExist()
        assertEquals(null, service.arrivedOn)

        press(count(2))
        onNodeWithText("Small echo", substring = true).assertIsDisplayed()
        assertEquals(tonight to SheetHeight.Half, lookingBack.day to lookingBack.height)

        press(count(2))
        onNodeWithText("Small echo", substring = true).assertDoesNotExist()
        assertEquals(SheetHeight.Down, lookingBack.height)
    }

    // Yesterday's page is at the top of the screen, or so far below it.
    private fun AndroidComposeUiTest<ComponentActivity>.scrollToYesterday(below: Float = 0f) {
        val list = onAllNodes(hasScrollToIndexAction()).onFirst()
        list.performScrollToNode(hasContentDescription("1 passage you wrote before"))
        list.performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, -below) }
        waitForIdle()
    }

    @Test
    fun `a page that the sheet would cover rises before it, until it stands clear`() {
        val long = List(40) { "Big task $it" }.joinToString("\n")

        onPage(earlier = listOf(long, "Small task"), words = long) {
            scrollToYesterday(below = 250f)
            press(count(1))

            assertEquals(396f, onNodeWithText("Small task").getUnclippedBoundsInRoot().bottom.value, 1f)
        }
    }

    @Test
    fun `a page that is higher than what the sheet leaves stands with its beginning in sight`() {
        val long = List(40) { "Small task $it" }.joinToString("\n")

        onPage(earlier = listOf(long)) {
            scrollToYesterday()
            press(count(1))

            count(1).assertIsDisplayed()
            onNodeWithText("Big echo", substring = true).assertIsDisplayed()
        }
    }

    @Test
    fun `the writing ends as the echoes come, and they go as it is taken up again`() = onPage {
        runOnUiThread {
            field.requestFocus()
            field.text.append(" done")
        }
        waitForIdle()
        press(count(2))
        assertEquals(false to SheetHeight.Half, field.isFocused to lookingBack.height)
        assertEquals(listOf("Big task done"), saved)

        runOnUiThread { field.requestFocus() }
        waitForIdle()
        assertEquals(true to SheetHeight.Down, field.isFocused to lookingBack.height)
    }

    @Test
    fun `Back takes the echoes from full to half and then away, and leaves the journal open`() = onPage {
        press(count(2))
        runOnUiThread { lookingBack.rest(SheetHeight.Full) }
        waitForIdle()
        onNodeWithText("2025").assertIsDisplayed()

        pressBack()
        onNodeWithText("2025").assertDoesNotExist()
        assertEquals(SheetHeight.Half, lookingBack.height)

        pressBack()
        assertEquals(SheetHeight.Down to false, lookingBack.height to activity!!.isFinishing)
    }

    @Test
    fun `echoes that are not useful go with their sheet and count, and come back where that did not reach the service`() = onPage {
        press(count(2))
        onNodeWithText("Not useful").performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
        count(2).assertDoesNotExist()
        onNodeWithText("Not useful").assertDoesNotExist()

        service.isTaken.complete(false)
        waitForIdle()
        count(2).assertIsDisplayed()
        onNode(hasText("Your choice couldn’t be saved. Try again.")).assertIsDisplayed()
    }

    @Test
    fun `no second answer is taken while one is on its way, and a sheet whose echoes are gone goes with them`() = onPage {
        press(count(2))
        onNodeWithText("Useful").performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
        onNodeWithText("Useful").assertIsNotEnabled()
        onNodeWithText("Not useful").assertIsNotEnabled()

        service.isTaken.complete(true)
        waitForIdle()
        onNodeWithText("Not useful").assertIsEnabled()

        service.found = emptyMap()
        waitForIdle()
        onNodeWithText("Not useful").assertDoesNotExist()
        assertEquals(SheetHeight.Down, lookingBack.height)
    }

    // The page of the big echo, and one for every day since.
    private val sinceMarch = List(204) { if (it == 0) "Big echo, and more" else "Small task" }

    @Test
    fun `an echo leads to its page, and one press of Back to tonight`() = onPage(sinceMarch) {
        press(count(2))
        onNodeWithText("Big echo").performClick()
        waitForIdle()
        onNodeWithText("Big echo, and more").assertIsDisplayed()
        onNodeWithContentDescription("March 14, 2026, read only").assertIsFocused()
        onNodeWithText("14 MAR 2026 · 7 MO").assertIsDisplayed()
        assertEquals(listOf(tonight to big.day), service.followed)

        pressBack()
        onNodeWithText("14 MAR 2026 · 7 MO").assertDoesNotExist()
        count(2).assertIsDisplayed()
        assertEquals(false, activity!!.isFinishing)
        assertEquals(
            listOf(EchoStep.Opened, EchoStep.Shown, EchoStep.Shown, EchoStep.Followed, EchoStep.WentBack),
            service.steps,
        )
    }

    @Test
    fun `the way is over once its person writes on tonight's page or opens the echoes of one`() = onPage(sinceMarch) {
        val tonightInSight = {
            onAllNodes(hasScrollToIndexAction()).onFirst().performScrollToNode(hasContentDescription("2 passages you wrote before"))
            waitForIdle()
        }
        val follow = {
            press(count(2))
            onNodeWithText("Big echo").performClick()
            waitForIdle()
            onNodeWithText("Back to tonight").assertIsDisplayed()
        }

        follow()
        tonightInSight()
        runOnUiThread { field.requestFocus() }
        waitForIdle()
        onNodeWithText("Back to tonight").assertDoesNotExist()

        follow()
        tonightInSight()
        press(count(2))
        press(count(2))
        assertEquals(SheetHeight.Down, lookingBack.height)
        onNodeWithText("Back to tonight").assertDoesNotExist()
    }

    @Test
    fun `words far below the date of a long page come into sight, and the date line has the focus`() {
        val long = List(80) { "Small task $it" }.plus("Big echo").joinToString("\n")
        val place = long.indexOf("Big echo")..long.lastIndex
        service.found = mapOf(tonight to listOf(big.copy(day = LocalDate.of(2026, 10, 2), place = place)))

        onPage(earlier = listOf(long, "Small task")) {
            press(count(1))
            onNodeWithText("Big echo").performClick()
            waitForIdle()

            val words = onNodeWithText(long).getUnclippedBoundsInRoot()
            val bar = onNodeWithText("2 OCT 2026 · 1 WK").getUnclippedBoundsInRoot()
            assertTrue("the page ends at ${words.bottom}, and the bar begins at ${bar.top}", words.bottom in 100.dp..bar.top)
            onNodeWithContentDescription("October 2, 2026, read only").assertIsFocused()
        }
    }

    @Test
    fun `a keyboard stops once at the date line of a page`() = onPage(earlier = List(3) { "Small task" }) {
        runOnUiThread {
            inputModes.requestInputMode(InputMode.Keyboard)
            activity!!.window.decorView.requestFocus()
        }
        waitForIdle()

        val stops = List(4) {
            onAllNodes(isRoot()).onFirst().performKeyInput { pressKey(Key.Tab) }
            waitForIdle()

            onAllNodes(isFocused()).fetchSemanticsNodes().flatMap { it.config[SemanticsProperties.ContentDescription] }
        }
        assertEquals(
            listOf(
                listOf("October 1, 2026, read only"),
                listOf("October 2, 2026, read only"),
                listOf("October 3, 2026, read only"),
                listOf("1 passage you wrote before"),
            ),
            stops,
        )
    }

    @Test
    fun `the held button leads to a page on the way, and the bar to the echoes that were followed`() = onPage(sinceMarch) {
        press(count(1))
        onNodeWithText("Big echo").performClick()
        waitForIdle()

        onNodeWithText("Back to tonight").performSemanticsAction(SemanticsActions.OnLongClick)
        waitForIdle()
        val days = onAllNodes(hasAnyAncestor(isPopup()) and hasClickAction())
        assertEquals(
            listOf("Tonight", "October 3, 2026", "March 14, 2026"),
            days.fetchSemanticsNodes().map { it.config[SemanticsProperties.Text].single().text },
        )

        days[1].performClick()
        waitForIdle()
        count(1).assertIsDisplayed()

        onNodeWithText("3 OCT 2026").performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
        onNodeWithText("Big echo").assertIsDisplayed()
        assertEquals(yesterday to SheetHeight.Half, lookingBack.day to lookingBack.height)
    }

    @Test
    fun `new echoes stand out until they were in sight for a while, and not while somebody writes`() = onPage {
        runOnUiThread { field.requestFocus() }
        service.arrivedOn = tonight
        mainClock.advanceTimeBy(5_000)
        assertEquals(tonight, service.arrivedOn)

        pressBack()
        mainClock.advanceTimeBy(2_000)
        assertEquals(tonight, service.arrivedOn)

        mainClock.advanceTimeBy(1_500)
        assertEquals(null, service.arrivedOn)
    }

    @Test
    fun `new echoes stand brighter for three seconds in front of somebody, whose time away does not count`() = onPage {
        val phone = activity!!.lifecycle as LifecycleRegistry
        service.arrivedOn = tonight
        waitForIdle()
        mainClock.advanceTimeBy(2_500)
        runOnUiThread { phone.currentState = Lifecycle.State.CREATED }
        mainClock.advanceTimeBy(60_000)
        assertEquals(tonight, service.arrivedOn)

        runOnUiThread { phone.currentState = Lifecycle.State.RESUMED }
        mainClock.advanceTimeBy(500)
        assertEquals(tonight, service.arrivedOn)
        mainClock.advanceTimeBy(1_000)
        assertEquals(null, service.arrivedOn)
    }
}
