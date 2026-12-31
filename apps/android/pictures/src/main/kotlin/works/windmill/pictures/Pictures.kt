package works.windmill.pictures

import android.content.ComponentName
import android.graphics.Insets
import android.os.Build
import android.os.Looper
import android.view.WindowInsets
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ComposeUiTestConfig
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.captureRoboImage
import com.github.takahirom.roborazzi.captureScreenRoboImage
import java.io.File
import java.text.BreakIterator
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
    fun hold() {
        val light = if (night) "night" else "notnight"
        RuntimeEnvironment.setQualifiers("$language-w${width}dp-h${height}dp-$light-$density")
        RuntimeEnvironment.setFontScale(textScale)

        // A library's tests know the empty activity that a page is drawn on, and an app's have to be told of it.
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
    }
}

// One picture in the repository. It shows the whole screen, or a part that is as high as it needs to be, once what leads
// there is done. Every machine draws it alike, but for half-transparent layers: each rounds a colour once more, and another
// processor may round it otherwise. `layers` is how many of them lie on each other, and a pixel may be one step off for each:
// a sheet darkens the page under it and is one, and a dialog over that sheet darkens both and is the second. What else came
// out otherwise somewhere, like a menu, a snackbar or words under a fade, has one.
// A picture of something that is loaded beside the drawing, like a photo, names it, and is not taken before it is there.
@OptIn(ExperimentalTestApi::class)
class Picture(
    val folder: String,
    val name: String,
    val phone: Phone,
    val wholeScreen: Boolean = true,
    val layers: Int = 0,
    val loaded: SemanticsMatcher? = null,
    val lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit = {},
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

// The texts that do not stand whole on a page where a phone is narrowest and its text is largest, in each language of the
// app, with their lines apart: those with a line that ends inside a word, and those that are cut at their end. What a
// person types is not among them.
class UnwholeTexts(val broken: List<String>, val cut: List<String>)

@OptIn(ExperimentalTestApi::class)
fun unwholeTexts(lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit = {}, page: @Composable () -> Unit): UnwholeTexts {
    val broken = mutableListOf<String>()
    val cut = mutableListOf<String>()

    for (language in listOf("en", "bn", "de", "es", "fr", "in", "pt-rBR", "ru")) {
        val layouts = mutableListOf<TextLayoutResult>()

        Phone(320, 640, language = language, textScale = 2f).hold()
        runAndroidComposeUiTest<ComponentActivity> {
            setContent(page)
            waitForIdle()
            lead()

            val isLaidOut = SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult)
            val nodes = onAllNodes(isLaidOut and !hasSetTextAction(), useUnmergedTree = true).fetchSemanticsNodes()
            runOnUiThread { nodes.forEach { it.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts) } }
        }

        broken += layouts.filter { it.breaksWord }.map { "$language: ${it.lines}" }
        cut += layouts.filter { it.isCut }.map { "$language: ${it.lines}…" }
    }

    return UnwholeTexts(broken, cut)
}

// The field is tapped, and the keyboard takes its part of the window.
@OptIn(ExperimentalTestApi::class)
fun AndroidComposeUiTest<ComponentActivity>.raiseKeyboard(height: Int) {
    val keyboard = WindowInsets.Builder().setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, height)).build()

    onNode(hasSetTextAction()).performClick()
    runOnUiThread { activity!!.window.decorView.dispatchApplyWindowInsets(keyboard) }
    waitForIdle()
}

// The first line of the field stays between the keyboard and the page's title.
@OptIn(ExperimentalTestApi::class)
fun AndroidComposeUiTest<ComponentActivity>.assertFieldInSightOverKeyboard(height: Int) {
    raiseKeyboard(height)

    val title = onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)).fetchSemanticsNodes().minBy { it.boundsInRoot.top }
    val field = onNode(hasSetTextAction() and isFocused()).fetchSemanticsNode()
    val inSight = field.boundsInRoot
    assertEquals(field.positionInRoot.y, inSight.top)
    assertTrue(inSight.top >= title.boundsInRoot.bottom)
    assertTrue(inSight.height >= 56)
    assertTrue(inSight.bottom <= activity!!.window.decorView.height - height)
}

private val TextLayoutResult.isCut get() = isLineEllipsized(lineCount - 1)

private val TextLayoutResult.lines
    get() = (0 until lineCount).joinToString("|") { layoutInput.text.substring(getLineStart(it), getLineEnd(it, visibleEnd = true)) }

private val TextLayoutResult.breaksWord: Boolean
    get() {
        val breaks = BreakIterator.getLineInstance().apply { setText(layoutInput.text.text) }
        return (0 until lineCount - 1).any { !breaks.isBoundary(getLineEnd(it)) }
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

// Holds what a module draws to its pictures, to the last step of a colour and one more for each layer. A picture changes
// only together with what it shows, and README.md says how it is taken anew. Once it is taken, what it shows loses its
// width, as it does for a moment while Android lays a window out anew, and has to stand that too.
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
                imageComparator = WithinSteps(picture.layers),
            ),
        )

        picture.phone.hold()
        runAndroidComposeUiTest<ComponentActivity>(ComposeUiTestConfig(effectContext = MotionOff)) {
            var hasWidth by mutableStateOf(true)
            mainClock.autoAdvance = false
            setContent {
                Box(Modifier.fillMaxSize()) {
                    val width = if (hasWidth) Modifier else Modifier.requiredWidth(0.dp)
                    Box(width.testTag("subject")) { picture.content() }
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

            hasWidth = false
            waitForIdle()
        }
    }

    private object MotionOff : MotionDurationScale {
        override val scaleFactor = 0f
    }
}
