package works.windmill.coach

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Test

class NearnessTest {
    // It is as high as the window, and half as wide.
    private val near = Nearness(photo = Size(100f, 200f)).apply { fit(Size(400f, 400f)) }
    private val middle = Offset(200f, 200f)

    private fun stands() = near.zoom to near.shift

    @Test
    fun `what lies under the fingers stays under them, and a photo comes no nearer than four times its size`() {
        near.move(Offset(200f, 100f), to = 2f)
        assertEquals(2f to Offset(0f, 100f), stands())

        near.move(middle, to = 6f)
        assertEquals(4f to Offset(0f, 200f), stands())

        near.move(middle, to = 0.5f)
        assertEquals(1f to Offset.Zero, stands())
    }

    @Test
    fun `one looks around as far as the photo goes, and not at all where there is no more of it`() {
        near.move(middle, to = 1f, way = Offset(50f, 50f))
        assertEquals(1f to Offset.Zero, stands())

        near.move(middle, to = 3f, way = Offset(30f, -40f))
        assertEquals(3f to Offset(30f, -40f), stands())

        near.move(middle, to = 3f, way = Offset(900f, -900f))
        assertEquals(3f to Offset(100f, -400f), stands())
    }

    @Test
    fun `a window that turns keeps the photo at its edges`() {
        near.move(middle, to = 4f, way = Offset(200f, 600f))
        assertEquals(4f to Offset(200f, 600f), stands())

        near.fit(Size(800f, 200f))
        assertEquals(4f to Offset(0f, 300f), stands())
    }
}
