package works.windmill.design.rows

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.design.R
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w400dp-h800dp-mdpi")
@OptIn(ExperimentalTestApi::class)
class SwipedRowTest {
    private var ink = Color.Unspecified

    // A set's row is 48 high, which is as much as the insets of a symbol would take above and below it.
    @Test
    fun `the symbol under a swiped row is whole, however low the row`() = runAndroidComposeUiTest<ComponentActivity> {
        val delete = Swipe("Delete", R.drawable.delete, destroys = true) {}
        setContent {
            WindmillTheme(Palette.Gym) {
                ink = MaterialTheme.colorScheme.onError
                Column(Modifier.testTag("page")) {
                    SwipedRow(RowPlace.Middle, onAway = {}) { Row(48) }
                    SwipedRow(RowPlace.Middle, onAway = {}) { Row(56) }
                    SwipedRow(RowPlace.Middle, onAway = {}) { Row(96) }
                    SwipedRow(RowPlace.Middle, fromStart = null, fromEnd = delete) { Row(49) }
                }
            }
        }

        assertEquals(listOf(18, 18, 18, 18), listOf(48, 56, 96, 49).map { symbolHeight(it) })
    }

    @Composable
    private fun Row(height: Int) = Box(Modifier.fillMaxWidth().height(height.dp).background(Color.Gray).testTag("$height"))

    // Of the symbol alone, which stands at the end of what the finger has uncovered.
    private fun AndroidComposeUiTest<ComponentActivity>.symbolHeight(row: Int): Int {
        onNodeWithTag("$row").performTouchInput {
            down(center)
            repeat(10) { moveBy(Offset(-13f, 0f)) }
        }
        waitForIdle()

        val drawn = onNodeWithTag("page").captureToImage().toPixelMap()
        onNodeWithTag("$row").performTouchInput { cancel() }
        waitForIdle()

        val before = listOf(48, 56, 96, 49).takeWhile { it != row }.sum()
        val inked = (before until before + row).filter { y -> (352 until 384).any { x -> drawn[x, y] == ink } }
        return if (inked.isEmpty()) 0 else inked.last() - inked.first() + 1
    }
}
