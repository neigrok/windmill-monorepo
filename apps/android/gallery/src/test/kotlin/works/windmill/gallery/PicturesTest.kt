package works.windmill.gallery

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.ComposeUiTestConfig
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import com.dropbox.differ.Image
import com.dropbox.differ.ImageComparator
import com.dropbox.differ.Mask
import com.dropbox.differ.SimpleImageComparator
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.captureRoboImage
import com.github.takahirom.roborazzi.captureScreenRoboImage
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import works.windmill.design.theme.Room
import works.windmill.design.theme.WindmillTheme

// Holds every sheet to its picture in the repository, to the last step of a colour, except for the few that say they
// differ by a step. A picture changes only together with what it shows, and README.md says how it is taken anew.
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [37])
@OptIn(ExperimentalTestApi::class, ExperimentalRoborazziApi::class)
class PicturesTest {
    private enum class Look(val folder: String, val dark: Boolean, val textScale: Float, val shows: List<Sheet>) {
        Day("day", dark = false, textScale = 1f, sheets),
        Night("night", dark = true, textScale = 1f, sheets),
        LargeText("text-130", dark = false, textScale = 1.3f, listOf(largeForms)),
        LargestText("text-200", dark = false, textScale = 2f, sheets),
        ;

        fun picture(sheet: Sheet) = File("pictures/$folder/${sheet.name.lowercase().replace(' ', '-')}.png")
    }

    @Test
    fun `every part looks as in its picture by day`() = assertUnchanged(Look.Day)

    @Test
    fun `every part looks as in its picture by night`() = assertUnchanged(Look.Night)

    @Test
    fun `the parts that take another form at large text look as in their picture`() = assertUnchanged(Look.LargeText)

    @Test
    fun `every part looks as in its picture at the largest text`() = assertUnchanged(Look.LargestText)

    @Test
    fun `there is a picture of each sheet and of nothing else, and together they weigh less than 3 MB`() {
        val wanted = Look.entries.flatMap { look -> look.shows.map(look::picture) }.toSet()
        val taken = File("pictures").walk().filter { it.extension == "png" }.toSet()

        assertEquals("without a picture", emptySet<File>(), wanted - taken)
        assertEquals("without a sheet", emptySet<File>(), taken - wanted)
        assertTrue("they weigh ${taken.sumOf(File::length)} bytes", taken.sumOf(File::length) < 3_000_000)
    }

    private fun assertUnchanged(look: Look) {
        val changed = look.shows.mapNotNull { sheet ->
            val failure = runCatching { compare(sheet, look) }.exceptionOrNull()
            failure?.let { "${look.picture(sheet)}: ${it.message?.lineSequence()?.first()}" }
        }

        assertEquals("build/outputs/roborazzi shows what has changed", emptyList<String>(), changed)
    }

    // Nothing moves here. With motion off a ring stands still, once the clock has run as long as a page waits with it.
    private fun compare(sheet: Sheet, look: Look) {
        RuntimeEnvironment.setQualifiers(if (sheet.overPage) "w412dp-h480dp-xhdpi" else "w412dp-h3000dp-xhdpi")
        RuntimeEnvironment.setFontScale(look.textScale)

        val options = RoborazziOptions(
            compareOptions = RoborazziOptions.CompareOptions(
                outputDirectoryPath = "build/outputs/roborazzi/${look.folder}",
                changeThreshold = if (sheet.sameEverywhere) 0f else 0.001f,
                imageComparator = OneStepAtMost,
            ),
        )

        runAndroidComposeUiTest<ComponentActivity>(ComposeUiTestConfig(effectContext = MotionOff)) {
            mainClock.autoAdvance = false
            setContent { Page(sheet, look) }
            mainClock.advanceTimeBy(1_000)
            mainClock.autoAdvance = true
            waitForIdle()

            // Some sheets stay blank until their window is asked to draw once more.
            runOnUiThread { activity!!.window.decorView.invalidate() }
            waitForIdle()

            if (sheet.overPage) {
                captureScreenRoboImage(look.picture(sheet), options)
            } else {
                onNodeWithTag("sheet").captureRoboImage(look.picture(sheet), options)
            }
        }
    }

    @Composable
    private fun Page(sheet: Sheet, look: Look) {
        WindmillTheme(Room.Shell, look.dark) {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
                Box(Modifier.testTag("sheet").fillMaxWidth().background(MaterialTheme.colorScheme.surface)) {
                    sheet.content()
                }
            }
        }
    }

    private object MotionOff : MotionDurationScale {
        override val scaleFactor = 0f
    }

    // Counts the pixels that differ. One that differs by more than a step of a colour makes the whole picture another.
    // A step in all three channels is 0.0068 of a distance, and two steps in one of them are 0.0078.
    private object OneStepAtMost : ImageComparator {
        private val anyStep = SimpleImageComparator(maxDistance = 0f)
        private val moreThanOne = SimpleImageComparator(maxDistance = 0.007f)

        override fun compare(left: Image, right: Image, diff: Mask?): ImageComparator.ComparisonResult {
            val stepped = anyStep.compare(left, right, diff)
            val further = moreThanOne.compare(left, right, diff)

            return if (further.pixelDifferences == 0) stepped else stepped.copy(pixelDifferences = stepped.pixelCount)
        }
    }
}
