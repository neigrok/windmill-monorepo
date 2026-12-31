package works.windmill.design.over

import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.click
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.v2.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.ShadowDialog
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BottomSheetTest {
    private val said = mutableListOf<String>()
    private var isOpen by mutableStateOf(true)

    @Test
    fun `a tap beside a sheet closes it, and so does a drag down, and Back`() = runComposeUiTest {
        setContent {
            WindmillTheme(Palette.Shell) { BottomSheet(isOpen, onClose = { said += "closed"; isOpen = false }) { Text("Big question?") } }
        }

        tapBeside()
        onNodeWithText("Big question?").assertDoesNotExist()
        isOpen = true
        dragDown()
        onNodeWithText("Big question?").assertDoesNotExist()
        isOpen = true
        pressBack()
        onNodeWithText("Big question?").assertDoesNotExist()

        assertEquals(listOf("closed", "closed", "closed"), said)
    }

    @Test
    fun `a sheet that waits for its answer stays where it stands, and Back leaves what lies under it`() = runComposeUiTest {
        setContent {
            WindmillTheme(Palette.Shell) { BottomSheet(isOpen, onClose = { said += "closed" }, onLeave = { said += "left" }) { Text("Big question?") } }
        }
        val stands = place()

        tapBeside()
        assertEquals(stands, place())
        dragDown()
        assertEquals(stands, place())
        assertEquals(emptyList<String>(), said)

        pressBack()
        assertEquals(stands, place())
        assertEquals(listOf("left"), said)
    }

    @Test
    fun `a sheet that is opened again while it goes down rises to where it stood`() = runComposeUiTest {
        setContent {
            WindmillTheme(Palette.Shell) { BottomSheet(isOpen, onClose = { isOpen = false }) { Text("Big question?") } }
        }
        val stands = place()

        mainClock.autoAdvance = false
        runOnUiThread { isOpen = false }
        mainClock.advanceTimeUntil { place() != stands }
        runOnUiThread { isOpen = true }
        mainClock.autoAdvance = true
        waitForIdle()
        assertEquals(stands, place())
    }

    private fun ComposeUiTest.place() = onNodeWithText("Big question?").fetchSemanticsNode().boundsInRoot

    private fun ComposeUiTest.tapBeside() {
        onNode(isDialog()).performTouchInput { click(Offset(centerX, 1f)) }
        waitForIdle()
    }

    private fun ComposeUiTest.dragDown() {
        onNodeWithText("Big question?").performTouchInput { swipe(center, center + Offset(0f, 400f)) }
        waitForIdle()
    }

    // A sheet has a window of its own, and Android sends Back to the one in front.
    @Suppress("DEPRECATION")
    private fun ComposeUiTest.pressBack() {
        runOnIdle { ShadowDialog.getLatestDialog().onBackPressed() }
        waitForIdle()
    }
}
