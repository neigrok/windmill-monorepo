package works.windmill.journal

import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.ExperimentalTestApi
import java.time.LocalDate
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

// The boards' own nights. A phone is as high here as the system's bars leave it.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val nights = listOf(
        DayPage(LocalDate.of(2026, 9, 24), "Quiet day. Parser notes done; nothing else moved at all."),
        DayPage(
            LocalDate.of(2026, 9, 25),
            "Long day. The walk home was the best part — the rain had just stopped and the street smelled of it.",
        ),
    )
    private val tonight = DayPage(
        LocalDate.of(2026, 9, 26),
        "Short walk, then an early night. The rain had stopped by six and I finally finished the book.",
    )
    private val longNight = tonight.copy(words = List(12) { tonight.words }.joinToString("\n\n"))

    // The same words above and in the field, where a line of one that is higher than the other's would show.
    private val bengaliNight = tonight.copy(words = "আজ বৃষ্টি থেমে গেছে।\nঅনেকক্ষণ হাঁটলাম, তারপর বইটা শেষ করলাম।\nShort walk.\n")

    private val pictures = Pictures(
        listOf(
            atRest("night", Phone(412, 839, night = true)),
            atRest("day", Phone(412, 839)),
            atRest("german", Phone(360, 724, language = "de")),
            atRest("bengali", Phone(360, 724, language = "bn", night = true)),
            atRest("text-200", Phone(412, 839, textScale = 2f)),
            atRest("wide", Phone(840, 852)),
            atRest("bengali-words", Phone(360, 724, language = "bn"), bengaliNight, listOf(bengaliNight.copy(day = nights[1].day))),
            atRest("a-long-night", Phone(412, 839), longNight),
        ),
    )

    private class Given(private val pages: List<DayPage>) : EarlierPages {
        override val count = pages.size

        override fun page(at: Int) = pages[at]
    }

    private class NoPages : Pages {
        override val maxBytes = 131_072

        override suspend fun save(day: LocalDate, words: String, over: String) = Saved.NotWritten
    }

    private fun atRest(name: String, phone: Phone, page: DayPage = tonight, earlier: List<DayPage> = nights) =
        Picture("at-rest", name, phone) { AtRest(page, earlier) }

    @Composable
    private fun AtRest(page: DayPage, earlier: List<DayPage>) {
        val scope = rememberCoroutineScope()
        val writing = remember { Writing(page, NoPages(), scope) }

        WindmillTheme(Palette.Journal) {
            JournalPage(writing, Given(earlier), checkNotNull(LocalActivity.current).window) {
                IconButton(R.drawable.book_2, "Journal", {})
            }
        }
    }

    @Test
    fun `at rest`() = pictures.assertUnchanged("at-rest")

    @Test
    fun `every picture is taken and none is left over`() = pictures.assertComplete(heaviest = 400_000)
}
