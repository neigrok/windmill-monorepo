package works.windmill.shell

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.shell.IntroductionShape.Stand

// How large the pictures of the way in are and where they stand, against the measures of the boards.
class WayInShapesTest {
    private val Dp.whole
        get() = Math.round(value)

    @Test
    fun `the picture is as wide as the words and stands a little over the middle, until it takes what they leave`() {
        fun picture(height: Dp, words: Dp, over: Dp): List<Any> {
            val shape = IntroductionShape(412.dp, height, 364.dp, words, besideSkip = 308.dp, over, largeText = false)
            return listOf(shape.stand, shape.picture.whole, shape.above.whole)
        }

        assertEquals(listOf(Stand.InTheMiddle, 364, 107), picture(height = 719.dp, words = 180.dp, over = 72.dp))
        assertEquals(listOf(Stand.InTheMiddle, 252, 72), picture(height = 560.dp, words = 210.dp, over = 72.dp))
        assertEquals(listOf(Stand.InTheMiddle, 364, 43), picture(height = 655.dp, words = 180.dp, over = 8.dp))
    }

    @Test
    fun `in large text the picture stands beside Skip once it would be small in the middle, and never vanishes`() {
        fun picture(words: Dp): List<Any> {
            val shape = IntroductionShape(360.dp, 600.dp, 312.dp, words, besideSkip = 190.dp, 72.dp, largeText = true)
            return listOf(shape.stand, shape.picture.whole, shape.above.whole)
        }

        assertEquals(listOf(Stand.InTheMiddle, 202, 72), picture(words = 300.dp))
        assertEquals(listOf(Stand.OverTheWords, 190, 8), picture(words = 330.dp))
        assertEquals(listOf(Stand.OverTheWords, 112, 8), picture(words = 700.dp))
    }

    @Test
    fun `on a phone that lies on its side the words stand beside the picture`() {
        val shape = IntroductionShape(800.dp, 200.dp, 560.dp, 140.dp, besideSkip = 704.dp, 72.dp, largeText = false)

        assertEquals(listOf(Stand.BesideTheWords, 184), listOf(shape.stand, shape.picture.whole))
    }

    @Test
    fun `a window is as tall as its picture, then as what is left, and none where it would be no window any more`() {
        fun window(height: Dp): List<Any> {
            val shape = WindowsShape(412.dp, height, head = 100.dp, widestName = 90.dp, leastName = 1f)
            return listOf(shape.window.whole, shape.tall.whole, shape.above.whole, shape.fits)
        }

        assertEquals(listOf(125, 517, 41, true), window(height = 740.dp))
        assertEquals(listOf(125, 440, 16, true), window(height = 600.dp))
        assertEquals(listOf(125, 370, 16, false), window(height = 530.dp))
    }

    @Test
    fun `a name without room makes all three smaller by a fifth at most, and none in large text`() {
        fun names(widest: Dp, least: Float): List<Any> {
            val shape = WindowsShape(360.dp, 700.dp, head = 100.dp, widestName = widest, leastName = least)
            return listOf(Math.round(shape.nameScale * 100), shape.fits)
        }

        assertEquals(listOf(100, true), names(widest = 90.dp, least = 1f))
        assertEquals(listOf(94, true), names(widest = 100.dp, least = 0.8f))
        assertEquals(listOf(94, false), names(widest = 100.dp, least = 1f))
        assertEquals(listOf(78, false), names(widest = 120.dp, least = 0.8f))
    }
}
