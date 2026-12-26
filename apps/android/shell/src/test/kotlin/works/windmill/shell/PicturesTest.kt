package works.windmill.shell

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasText
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.press

// The way in. A phone is as high here as the system's bars leave it. Glass is heavy, so three pictures have it, those
// that cut it hardest, and sixteen stripes stand for it in the others.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val small = Phone(360, 592)
    private val wide = Phone(840, 852)
    private val largest = Phone(360, 724, language = "in", textScale = 2f)

    private val pictures = Pictures(
        wayIn("day", Phone(412, 839), pages = 1..4) +
            wayIn("bn", Phone(360, 724, language = "bn")) +
            wayIn("night", Phone(412, 839, night = true)) +
            wayIn("text-200", largest) +
            wayIn("small", small) +
            wayIn("on-its-side", Phone(800, 312)) +
            wayIn("wide", wide) +
            listOf(
                picture("fr", "where-to-start", Phone(360, 724, language = "fr")) { InStripes { WhereToStart({}) } },
                picture("glass", "small-where-to-start", small) { Shell { WhereToStart({}, onSignIn = {}) } },
                introduction("glass", "wide", wide, page = 2) { Shell(it) },
                picture("glass", "text-200-where-to-start", largest) { Shell { WhereToStart({}, onSignIn = {}) } },
            ),
    )

    // The second page of the introduction has the most to say, and the first one Windmill's name.
    private fun wayIn(folder: String, phone: Phone, pages: IntRange = 1..2): List<Picture> =
        pages.map { page -> introduction(folder, "introduction", phone, page) { InStripes(it) } } +
            picture(folder, "where-to-start", phone) { InStripes { WhereToStart({}) } } +
            picture(folder, "where-to-start-kept-work", phone) {
                InStripes { WhereToStart({}, onSignIn = {}, keptWork = true) }
            }

    private fun introduction(
        folder: String,
        name: String,
        phone: Phone,
        page: Int,
        around: @Composable (@Composable () -> Unit) -> Unit,
    ) = picture(
        folder,
        "$name-$page",
        phone,
        lead = {
            val next = RuntimeEnvironment.getApplication().getString(R.string.next)
            repeat(page - 1) { press(hasText(next)) }
        },
    ) {
        around { Introduction(onDone = {}) }
    }

    // Each has the mill, a round picture or an arch in it, and machines draw such edges a step apart.
    private fun picture(
        folder: String,
        name: String,
        phone: Phone,
        lead: ComposeUiTest.() -> Unit = {},
        content: @Composable () -> Unit,
    ) = Picture(folder, name, phone, sameEverywhere = false, lead = lead, content = content)

    @Composable
    private fun Shell(content: @Composable () -> Unit) = WindmillTheme(Palette.Shell, content = content)

    @Composable
    private fun InStripes(content: @Composable () -> Unit) {
        CompositionLocalProvider(LocalResources provides Striped(LocalResources.current)) { Shell(content) }
    }

    @Suppress("DEPRECATION")
    private class Striped(whole: Resources) : Resources(whole.assets, whole.displayMetrics, whole.configuration) {
        override fun getDrawable(id: Int, theme: Theme?): Drawable {
            val drawable = super.getDrawable(id, theme) as? BitmapDrawable ?: return super.getDrawable(id, theme)
            val board = Bitmap.createBitmap(drawable.bitmap.width, drawable.bitmap.height, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(board)
            val band = board.height / 16f

            for (row in 0..15) {
                val paint = Paint().apply { color = if (row % 2 == 0) Color.LTGRAY else Color.GRAY }
                canvas.drawRect(0f, row * band, board.width.toFloat(), (row + 1) * band, paint)
            }

            return BitmapDrawable(this, board)
        }
    }

    @Test
    fun `the way in looks as in its pictures by day`() = pictures.assertUnchanged("day")

    @Test
    fun `the way in looks as in its pictures by night`() = pictures.assertUnchanged("night")

    @Test
    fun `the way in looks as in its pictures in Bengali`() = pictures.assertUnchanged("bn")

    @Test
    fun `a long French name makes the names of all three windows smaller`() = pictures.assertUnchanged("fr")

    @Test
    fun `the way in looks as in its pictures in Indonesian at the largest text`() = pictures.assertUnchanged("text-200")

    @Test
    fun `the way in looks as in its pictures on a small phone`() = pictures.assertUnchanged("small")

    @Test
    fun `the way in looks as in its pictures on a phone's side`() = pictures.assertUnchanged("on-its-side")

    @Test
    fun `the way in looks as in its pictures in a wide window`() = pictures.assertUnchanged("wide")

    @Test
    fun `heads and hands stay in the glass where it is cut hardest`() = pictures.assertUnchanged("glass")

    @Test
    fun `there is a picture of each and of nothing else, and together they weigh less than 1450 KB`() =
        pictures.assertComplete(heaviest = 1_450_000)
}
