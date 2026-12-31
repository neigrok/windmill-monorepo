package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.runEmptyComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.GymRoom
import works.windmill.journal.JournalRoom
import works.windmill.roadmap.RoadmapRoom

// Android draws the splash before the app can say a colour, so it reads ours from the resources.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class LaunchTest {
    private fun ground(night: Boolean): String {
        RuntimeEnvironment.setQualifiers(if (night) "night" else "notnight")
        return "%08X".format(RuntimeEnvironment.getApplication().getColor(R.color.ground))
    }

    @Test
    fun `the splash stands on the ground that the first page has`() = runEmptyComposeUiTest {
        var day = Color.Unspecified
        var night = Color.Unspecified
        Robolectric.buildActivity(ComponentActivity::class.java).setup().get().setContent {
            WindmillTheme(Palette.Shell, dark = false) { day = MaterialTheme.colorScheme.surface }
            WindmillTheme(Palette.Shell, dark = true) { night = MaterialTheme.colorScheme.surface }
        }
        waitForIdle()

        val firstPage = listOf(day, night).map { "%08X".format(it.toArgb()) }
        assertEquals(firstPage, listOf(ground(night = false), ground(night = true)))
    }

    // A store that an older version made is put in order first, which takes seconds where it holds years.
    @Test
    fun `a room whose store takes long to open shows that it loads, and one that opens at once does not`() = runEmptyComposeUiTest {
        val rooms = listOf<@Composable () -> Unit>({ GymRoom(menu = {}) }, { JournalRoom(menu = {}) }, { RoadmapRoom(menu = {}) })
        mainClock.autoAdvance = false

        val loads = rooms.map { room ->
            val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
            activity.get().setContent { WindmillTheme(Palette.Shell) { room() } }
            val seen = listOf(200L, 200L).map { passed ->
                mainClock.advanceTimeBy(passed)
                onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.ProgressBarRangeInfo)).fetchSemanticsNodes().size
            }
            activity.pause().stop().destroy()
            seen
        }
        assertEquals(List(3) { listOf(0, 1) }, loads)
    }
}
