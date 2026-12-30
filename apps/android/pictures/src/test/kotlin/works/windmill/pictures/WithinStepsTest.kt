package works.windmill.pictures

import com.dropbox.differ.Color
import com.dropbox.differ.Image
import org.junit.Assert.assertEquals
import org.junit.Test

class WithinStepsTest {
    private val drawn = Dots(Color(100, 100, 100))

    @Test
    fun `a picture without a layer is the same to the last step`() {
        val same = WithinSteps(0).compare(drawn, Dots(Color(100, 100, 100)))
        val oneOff = WithinSteps(0).compare(drawn, Dots(Color(100, 101, 100)))

        assertEquals(listOf(0, 1), listOf(same, oneOff).map { it.pixelDifferences })
    }

    @Test
    fun `under one layer every channel may be a step off, and none two`() {
        val oneOffInEach = WithinSteps(1).compare(drawn, Dots(Color(101, 99, 101)))
        val twoOffInOne = WithinSteps(1).compare(drawn, Dots(Color(100, 102, 100)))

        assertEquals(listOf(0, 1), listOf(oneOffInEach, twoOffInOne).map { it.pixelDifferences })
    }

    @Test
    fun `under two layers every channel may be two steps off, and none three`() {
        val twoOffInEach = WithinSteps(2).compare(drawn, Dots(Color(102, 98, 102)))
        val threeOffInOne = WithinSteps(2).compare(drawn, Dots(Color(100, 100, 97)))

        assertEquals(listOf(0, 1), listOf(twoOffInEach, threeOffInOne).map { it.pixelDifferences })
    }

    @Test
    fun `a picture of another size differs in every pixel`() {
        val wider = WithinSteps(2).compare(drawn, Dots(Color(100, 100, 100), Color(100, 100, 100)))

        assertEquals(2, wider.pixelDifferences)
    }

    private class Dots(vararg val dots: Color) : Image {
        override val width = dots.size
        override val height = 1

        override fun getPixel(x: Int, y: Int) = dots[x]
    }
}
