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
            sheets.map { taken("text-200", it, textScale = 2f) } +
            taken("on-its-side", standingSheet, Phone(915, 412)) +
            taken("unfolded", standingSheet, Phone(840, 883, night = true)),
    )

    private fun taken(folder: String, sheet: Sheet, night: Boolean = false, textScale: Float = 1f): Picture {
        val height = sheet.window?.value?.toInt() ?: 3_000

        return taken(folder, sheet, Phone(412, height, "xhdpi", night = night, textScale = textScale))
    }

    private fun taken(folder: String, sheet: Sheet, phone: Phone) = Picture(
        folder,
        name = sheet.name.lowercase().replace(' ', '-'),
        phone = phone,
        wholeScreen = sheet.window != null,
        sameEverywhere = sheet.sameEverywhere,
    ) {
        WindmillTheme(Palette.Shell) {
            val page = if (sheet.window != null) Modifier.fillMaxSize() else Modifier.fillMaxWidth()
            Box(page.background(MaterialTheme.colorScheme.surface)) { sheet.content() }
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
    fun `a sheet beside its page stands at full on a phone on its side`() = pictures.assertUnchanged("on-its-side")

    @Test
    fun `a sheet beside its page is as wide as a column on a phone that is unfolded`() = pictures.assertUnchanged("unfolded")

    @Test
    fun `there is a picture of each sheet and of nothing else, and together they weigh less than 3,5 MB`() =
        pictures.assertComplete(heaviest = 3_500_000)
}
