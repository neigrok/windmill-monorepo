package works.windmill.app

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.runEmptyComposeUiTest
import androidx.compose.ui.test.v2.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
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
    fun `a room whose store takes long to open shows that it loads, and one that opens at once does not`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        val rooms = listOf<@Composable () -> Unit>({ GymRoom(menu = {}) }, { JournalRoom(menu = {}) }, { RoadmapRoom(menu = {}) })

        runComposeUiTest {
            var open by mutableIntStateOf(0)
            mainClock.autoAdvance = false
            setContent { WindmillTheme(Palette.Shell) { key(open) { rooms[open]() } } }

            val loads = rooms.indices.map { room ->
                open = room
                listOf(200L, 200L).map { passed ->
                    mainClock.advanceTimeBy(passed)
                    onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.ProgressBarRangeInfo)).fetchSemanticsNodes().size
                }
            }
            assertEquals(List(3) { listOf(0, 1) }, loads)
        }
    }
}
