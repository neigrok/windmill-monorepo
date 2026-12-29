package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.width
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.gym.GymRoom
import works.windmill.journal.JournalRoom
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.Room

// Where the frame's parts stand on the boards: S.11 of the Shell, and GY-85 of the Gym for a wide window. The pictures
// hold what is drawn to what was drawn before, and this holds it to Figma.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class MeasuresTest {
    private fun standingIn(room: Room, window: String, uses: ComposeUiTest.() -> Unit) = runEmptyComposeUiTest {
        RuntimeEnvironment.setQualifiers("$window-mdpi")
        val phone = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        phone.get().setContent { Windmill(Pages(Page.InRoom(room)), remembersNothing(), journal = { JournalRoom(it) }, gym = { GymRoom(it) }, roadmap = { RoadmapRoom(it) }) }
        waitForIdle()

        uses()
        phone.close()
    }

    private val DpRect.middle
        get() = (top + bottom) / 2

    @Test
    fun `the symbol that leads a bar draws 40 dp in a place of 48, and the title begins at 56`() =
        standingIn(Room.Gym, window = "w412dp-h915dp") {
            val symbol = onNodeWithContentDescription("Gym").getBoundsInRoot()
            val title = onNode(hasText("Routines") and isHeading()).getBoundsInRoot()

            assertEquals(listOf(8.dp, 48.dp, 56.dp), listOf(symbol.left, symbol.right, title.left))
            assertEquals(listOf(32.dp, 32.dp), listOf(symbol.middle, title.middle))
        }

    @Test
    fun `the rooms' menu is as wide from every room`() {
        val widths = mutableMapOf<Room, Any>()

        for (room in Room.entries) {
            standingIn(room, window = "w412dp-h915dp") {
                onNodeWithContentDescription(RuntimeEnvironment.getApplication().getString(room.title)).performClick()
                waitForIdle()
                widths[room] = onNode(hasText("You") and hasClickAction()).getBoundsInRoot().width
            }
        }

        // The menu's own 208 dp, less 4 on each side of what it holds.
        assertEquals(Room.entries.associateWith { 200.dp }, widths)
    }

    @Test
    fun `in a wide window the room's symbol stands on the title's line, and its places begin 100 dp down`() =
        standingIn(Room.Gym, window = "w840dp-h900dp") {
            val symbol = onNodeWithContentDescription("Gym").getBoundsInRoot()
            val title = onNode(hasText("Routines") and isHeading()).getBoundsInRoot()
            val firstPlace = onNode(hasText("Routines") and isSelectable()).getBoundsInRoot()

            assertEquals(listOf(32.dp, 32.dp, 100.dp), listOf(symbol.middle, title.middle, firstPlace.top))
        }
}
