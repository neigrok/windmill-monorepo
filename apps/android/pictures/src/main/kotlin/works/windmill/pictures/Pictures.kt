package works.windmill.pictures

import android.content.ComponentName
import android.os.Build
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.snapshots.Snapshot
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
import androidx.compose.ui.text.TextLayoutResult
import com.dropbox.differ.SimpleImageComparator
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.captureRoboImage
import com.github.takahirom.roborazzi.captureScreenRoboImage
import java.io.File
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.util.ReflectionHelpers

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

        // A library's tests know the empty activity that a page is drawn on, and an app's have to be told of it.
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
    }
}

// One picture in the repository. It shows the whole screen, or a part that is as high as it needs to be, once what leads
// there is done. Every machine draws it alike, unless it is marked: then any of its pixels may be a step off, and none two.
// Whatever is scrolled or fades is marked from the beginning, for a fade under a bar may differ by such a step.
// A picture of something that is loaded beside the drawing, like a photo, names it, and is not taken before it is there.
@OptIn(ExperimentalTestApi::class)
class Picture(
    val folder: String,
    val name: String,
    val phone: Phone,
    val wholeScreen: Boolean = true,
    val sameEverywhere: Boolean = true,
    val loaded: SemanticsMatcher? = null,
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

// Waits for what another thread brings, which neither the clock of a test nor an idle screen knows of. Every such wait
// goes through here. The main thread goes on meanwhile, with the phone's own clock, and what has changed is brought to
// the screens: Compose does that by itself only until the first test of a process has ended.
@OptIn(ExperimentalTestApi::class)
fun ComposeUiTest.waitUntilSo(what: String? = null, isSo: () -> Boolean) = waitUntil(what, timeoutMillis = 30_000) {
    shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20))
    Snapshot.sendApplyNotifications()
    isSo()
}

// The texts of a page that break inside a word where a phone is narrowest and its text is largest, in each language of the
// app, with their lines apart. A text may break between words alone.
@OptIn(ExperimentalTestApi::class)
fun brokenWords(page: @Composable () -> Unit): List<String> {
    val languages = listOf("en", "bn", "de", "es", "fr", "in", "pt-rBR", "ru")
    val isLaidOut = SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult)

    return languages.flatMap { language ->
        val texts = mutableListOf<TextLayoutResult>()

        Phone(320, 640, language = language, textScale = 2f).hold()
        runAndroidComposeUiTest<ComponentActivity> {
            setContent(page)
            waitForIdle()

            val nodes = onAllNodes(isLaidOut, useUnmergedTree = true).fetchSemanticsNodes()
            runOnUiThread { nodes.forEach { it.config[SemanticsActions.GetTextLayoutResult].action?.invoke(texts) } }
        }

        texts.map { it.lines }.filter(::endInsideWord).map { "$language: ${it.joinToString("|")}" }
    }
}

private val TextLayoutResult.lines: List<String>
    get() = (0 until lineCount).map { layoutInput.text.substring(getLineStart(it), getLineEnd(it)) }

private fun endInsideWord(lines: List<String>): Boolean {
    val marks = setOf(CharCategory.NON_SPACING_MARK, CharCategory.COMBINING_SPACING_MARK)
    val isInWord = { sign: Char -> sign.isLetterOrDigit() || sign.category in marks }

    return lines.zipWithNext().any { (line, next) -> isInWord(line.last()) && isInWord(next.first()) }
}

// The machines keep one Android for tests, so it is told to give another number for itself while something is done.
fun onAndroid(number: Int, act: () -> Unit) {
    val own = Build.VERSION.SDK_INT

    ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", number)
    try {
        act()
    } finally {
        ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", own)
    }
}

// Until something is on the screen, like a photo or a copied text.
@OptIn(ExperimentalTestApi::class)
fun ComposeUiTest.waitFor(what: SemanticsMatcher) {
    waitUntilSo("${what.description} is on the screen") { onAllNodes(what).fetchSemanticsNodes().isNotEmpty() }
    waitForIdle()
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
                changeThreshold = 0f,
                imageComparator = SimpleImageComparator(maxDistance = if (picture.sameEverywhere) 0f else ONE_STEP),
            ),
        )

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
            picture.loaded?.let { waitFor(it) }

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

    private companion object {
        // A step of a colour in all three channels is 0.0068 of a distance, and two steps in one of them are 0.0078.
        const val ONE_STEP = 0.007f
    }
}
