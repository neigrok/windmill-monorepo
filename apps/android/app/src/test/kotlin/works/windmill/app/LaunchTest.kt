package works.windmill.app

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.runEmptyComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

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
}
