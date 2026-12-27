package works.windmill.pictures

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ComposeUiTestConfig
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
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
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

// The phone a picture is taken on, and how its owner has set it. A language is named as Android's folders name it.
class Phone(
    private val width: Int,
    private val height: Int,
    private val density: String = "mdpi",
    private val language: String = "en",
    private val night: Boolean = false,
    private val textScale: Float = 1f,
) {
    internal fun hold() {
        val light = if (night) "night" else "notnight"
        RuntimeEnvironment.setQualifiers("$language-w${width}dp-h${height}dp-$light-$density")
        RuntimeEnvironment.setFontScale(textScale)
    }
}

// One picture in the repository. It shows the whole screen, or a part that is as high as it needs to be, once what leads
// there is done. Every machine draws it alike, unless it is marked: then a pixel here and there is a step off.
@OptIn(ExperimentalTestApi::class)
class Picture(
    val folder: String,
    val name: String,
    val phone: Phone,
    val wholeScreen: Boolean = true,
    val sameEverywhere: Boolean = true,
    // A scrim over the page comes out one step off on another machine, wherever it lies.
    val isUnderScrim: Boolean = false,
    val lead: ComposeUiTest.() -> Unit = {},
    val content: @Composable () -> Unit,
) {
    val file = File("pictures/$folder/$name.png")
}

// Presses as TalkBack does, on the way to a picture. A finger leaves a ripple, which fades by the clock on the wall.
@OptIn(ExperimentalTestApi::class)
fun ComposeUiTest.press(what: SemanticsMatcher) {
    onNode(what and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
}

// Holds what a module draws to its pictures, to the last step of a colour, except for those that are marked. A picture
// changes only together with what it shows, and README.md says how it is taken anew.
@OptIn(ExperimentalTestApi::class, ExperimentalRoborazziApi::class)
class Pictures(private val all: List<Picture>) {
    fun assertUnchanged(folder: String) {
        val changed = all.filter { it.folder == folder }.mapNotNull { picture ->
            val failure = runCatching { compare(picture) }.exceptionOrNull()
            failure?.let { "${picture.file}: ${it.message?.lineSequence()?.first()}" }
        }

        assertEquals("build/outputs/roborazzi shows what has changed", emptyList<String>(), changed)
    }

    fun assertComplete(heaviest: Long) {
        val wanted = all.map(Picture::file).toSet()
        val taken = File("pictures").walk().filter { it.extension == "png" }.toSet()
        val weight = taken.sumOf(File::length)

        assertEquals("without a picture", emptySet<File>(), wanted - taken)
        assertEquals("of nothing that is drawn", emptySet<File>(), taken - wanted)
        assertTrue("they weigh $weight bytes", weight < heaviest)
    }

    // Nothing moves here. With motion off a ring stands still, once the clock has run as long as a page waits with it.
    private fun compare(picture: Picture) {
        val options = RoborazziOptions(
            compareOptions = RoborazziOptions.CompareOptions(
                outputDirectoryPath = "build/outputs/roborazzi/${picture.folder}",
                changeThreshold = when {
                    picture.isUnderScrim -> 0.9f
                    picture.sameEverywhere -> 0f
                    else -> 0.001f
                },
                imageComparator = OneStepAtMost,
            ),
        )

        // A library's tests know the empty activity that pictures are drawn on, and an app's have to be told of it.
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))

        picture.phone.hold()
        runAndroidComposeUiTest<ComponentActivity>(ComposeUiTestConfig(effectContext = MotionOff)) {
            mainClock.autoAdvance = false
            setContent {
                Box(Modifier.fillMaxSize()) {
                    Box(Modifier.testTag("subject")) { picture.content() }
                }
            }
            mainClock.advanceTimeBy(1_000)
            mainClock.autoAdvance = true
            picture.lead(this)
            waitForIdle()

            // Some pages stay blank until their window is asked to draw once more.
            runOnUiThread { activity!!.window.decorView.invalidate() }
            waitForIdle()

            if (picture.wholeScreen) {
                captureScreenRoboImage(picture.file, options)
            } else {
                onNodeWithTag("subject").captureRoboImage(picture.file, options)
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
