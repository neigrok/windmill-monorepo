package works.windmill.journal

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import org.junit.Assert.assertEquals
import org.junit.Test

class SlidingBarTest {
    private val bar = SlidingBar().apply { height = 100f }

    private fun scroll(moved: Float, left: Float = 0f): Offset =
        bar.onPostScroll(Offset(0f, moved), Offset(0f, left), NestedScrollSource.UserInput)

    @Test
    fun `it leaves with the words and is back as soon as they turn round, and takes nothing of the scroll`() {
        assertEquals(Offset.Zero, scroll(-60f))
        assertEquals(60f, bar.away)

        scroll(-500f)
        assertEquals(100f, bar.away)

        scroll(30f)
        assertEquals(70f, bar.away)
    }

    @Test
    fun `it stands while the page does not move, and a page that cannot move brings it back`() {
        scroll(moved = 0f, left = -80f)
        assertEquals(0f, bar.away)

        scroll(-100f)
        scroll(moved = 0f, left = 100f)
        assertEquals(0f, bar.away)
    }
}
