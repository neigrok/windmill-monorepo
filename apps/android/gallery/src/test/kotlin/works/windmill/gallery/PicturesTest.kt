package works.windmill.gallery

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.Modifier
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
class PicturesTest {
    private val pictures = Pictures(
        sheets.map { taken("day", it) } +
            sheets.map { taken("night", it, night = true) } +
            taken("text-130", largeForms, textScale = 1.3f) +
            sheets.map { taken("text-200", it, textScale = 2f) },
    )

    private fun taken(folder: String, sheet: Sheet, night: Boolean = false, textScale: Float = 1f): Picture {
        val height = if (sheet.overPage) 480 else 3_000

        return Picture(
            folder,
            name = sheet.name.lowercase().replace(' ', '-'),
            phone = Phone(412, height, "xhdpi", night = night, textScale = textScale),
            wholeScreen = sheet.overPage,
            sameEverywhere = sheet.sameEverywhere,
        ) {
            WindmillTheme(Palette.Shell) {
                val page = if (sheet.overPage) Modifier.fillMaxSize() else Modifier.fillMaxWidth()
                Box(page.background(MaterialTheme.colorScheme.surface)) { sheet.content() }
            }
        }
    }

    @Test
    fun `every part looks as in its picture by day`() = pictures.assertUnchanged("day")

    @Test
    fun `every part looks as in its picture by night`() = pictures.assertUnchanged("night")

    @Test
    fun `the parts that take another form at large text look as in their picture`() =
        pictures.assertUnchanged("text-130")

    @Test
    fun `every part looks as in its picture at the largest text`() = pictures.assertUnchanged("text-200")

    @Test
    fun `there is a picture of each sheet and of nothing else, and together they weigh less than 3 MB`() =
        pictures.assertComplete(heaviest = 3_000_000)
}
