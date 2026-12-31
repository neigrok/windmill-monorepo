package works.windmill.design.pages

import android.graphics.Insets
import android.view.WindowInsets
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w400dp-h800dp-mdpi")
@OptIn(ExperimentalTestApi::class)
class PageFrameTest {
    private var foot by mutableStateOf<Dp?>(null)

    // Android's own bars take 20 above, which is the page's bar to leave free, and 40 below.
    @Test
    fun `a foot has at most what the bar leaves, and the page what both leave`() = runAndroidComposeUiTest<ComponentActivity> {
        setContent {
            WindmillTheme(Palette.Shell) {
                PageFrame(
                    bar = { Box(Modifier.fillMaxWidth().height(100.dp).testTag("bar")) },
                    foot = { foot?.let { Box(Modifier.fillMaxWidth().height(it).testTag("foot")) } },
                ) { Box(Modifier.padding(it).fillMaxSize().testTag("page")) }
            }
        }
        val bars = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), Insets.of(0, 20, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), Insets.of(0, 0, 0, 40))
            .build()
        runOnUiThread { activity!!.window.decorView.dispatchApplyWindowInsets(bars) }
        assertEquals(listOf(0 to 100, 100 to 760), listOf("bar", "page").map { place(it) })

        foot = 60.dp
        assertEquals(listOf(0 to 100, 100 to 740, 740 to 800), listOf("bar", "page", "foot").map { place(it) })

        foot = 900.dp
        assertEquals(listOf(0 to 100, 100 to 800), listOf("bar", "foot").map { place(it) })
    }

    private fun AndroidComposeUiTest<ComponentActivity>.place(tag: String): Pair<Int, Int> {
        waitForIdle()
        val place = onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot
        return place.top.toInt() to place.bottom.toInt()
    }
}
