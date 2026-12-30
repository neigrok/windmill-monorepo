package works.windmill.gallery

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.acts.Button
import works.windmill.design.acts.Field
import works.windmill.design.over.LoweredBar
import works.windmill.design.over.SheetHeight
import works.windmill.design.over.StandingSheet
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class StandingSheetTest {
    private var height by mutableStateOf(SheetHeight.Down)
    private val heights = mutableListOf<SheetHeight>()
    private var taps = 0

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun onPage(steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) = runAndroidComposeUiTest<ComponentActivity> {
        setContent {
            WindmillTheme(Palette.Shell) {
                Box(Modifier.fillMaxSize()) {
                    Column {
                        Field(rememberTextFieldState(), "Line")
                        Button("Page", { taps += 1 })
                    }
                    Box(Modifier.align(Alignment.BottomCenter)) {
                        LoweredBar(true, "14 MAR", "14 March", opens = "Show the passages", onOpen = { height = SheetHeight.Half }) {
                            Button("Back to tonight", {})
                        }
                    }
                    StandingSheet("Passages", height, { heights += it; height = it }) {
                        Box(Modifier.weight(1f)) { Text("Passage") }
                        Text("Foot")
                    }
                }
            }
        }
        steps()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.raise(to: SheetHeight) {
        height = to
        waitForIdle()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.pressBack() {
        runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
        waitForIdle()
    }

    @Test
    fun `Back takes the sheet from full to half and then away, and what it holds ends at the window's foot at both`() = onPage {
        raise(SheetHeight.Full)
        val footAtFull = onNodeWithText("Foot").getUnclippedBoundsInRoot().bottom

        pressBack()
        val footAtHalf = onNodeWithText("Foot").getUnclippedBoundsInRoot().bottom

        pressBack()

        assertEquals(listOf(839.dp, 839.dp), listOf(footAtFull, footAtHalf))
        assertEquals(listOf(SheetHeight.Half, SheetHeight.Down), heights)
    }

    @Test
    fun `a page is written on beside a sheet at half, and a tap on it closes a sheet at full`() = onPage {
        onNode(hasSetTextAction()).performClick()

        raise(SheetHeight.Half)
        onNode(hasSetTextAction()).assertIsFocused().performTextInput("Big task")
        onNodeWithText("Page").performClick()

        raise(SheetHeight.Full)
        onRoot().performTouchInput { click(Offset(centerX, 10f)) }

        onNode(hasSetTextAction()).assertIsFocused().assertTextContains("Big task")
        assertEquals(1, taps)
        assertEquals(SheetHeight.Down, height)
    }

    @Test
    fun `a tap or a drag upwards on the bar opens the sheet, and a drag down lets it down to the bar`() = onPage {
        val bar = onNode(hasText("14 MAR") and hasClickAction())

        bar.performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
        val tapped = height

        onRoot().performTouchInput { swipeDown(startY = centerY + 100, endY = bottom) }
        waitForIdle()
        val letDown = height

        bar.performTouchInput { swipeUp() }
        waitForIdle()
        val drawnUp = height

        assertEquals(listOf(SheetHeight.Half, SheetHeight.Down, SheetHeight.Half), listOf(tapped, letDown, drawnUp))
    }

    @Test
    fun `on a phone on its side the sheet stands at full, and Back closes it`() {
        RuntimeEnvironment.setQualifiers("en-w839dp-h412dp-land-mdpi")

        onPage {
            raise(SheetHeight.Half)
            pressBack()
        }

        assertEquals(listOf(SheetHeight.Full, SheetHeight.Down), heights)
    }
}
