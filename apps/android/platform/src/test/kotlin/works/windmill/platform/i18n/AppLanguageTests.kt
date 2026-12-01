package works.windmill.platform.i18n

import android.os.LocaleList
import java.time.LocalDate
import java.time.LocalTime
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.platform.R
import works.windmill.platform.spelled

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class AppLanguageTests {
    private fun language(tags: String) = AppLanguage.of(LocaleList.forLanguageTags(tags)).toLanguageTag()

    private fun formatting(tags: String) = AppLanguage.formatting(LocaleList.forLanguageTags(tags)).toLanguageTag()

    private fun formats(tag: String) = Formats(Locale.forLanguageTag(tag))

    @Test fun theAppSpeaksThePersonsFirstLanguageItShipsMatchedByLanguageAlone() {
        val lists = listOf(
            "de-AT" to "de", "pt-PT" to "pt", "pt-BR" to "pt", "es-MX" to "es", "fr-CA" to "fr", "ru-RU" to "ru", "bn-BD" to "bn",
            "id" to "id", "in-ID" to "id", "en-GB" to "en", "ja" to "en", "ja-JP,de-CH" to "de", "ar-EG,pl" to "en", "ru,en-GB" to "ru",
            "en-XA" to "en", "" to "en",
        )
        assertEquals(lists, lists.map { (tags, _) -> tags to language(tags) })
    }

    // Each of the eight answers to its own language, and the locale config names the same eight.
    @Test fun everyShippedLanguageAnswersToItself() {
        assertEquals(listOf("en", "de", "es", "fr", "pt", "ru", "bn", "id"), AppLanguage.shipped.map { it.toLanguageTag() })
        assertEquals(AppLanguage.shipped.map { it.toLanguageTag() }, AppLanguage.shipped.map { language(it.toLanguageTag()) })
    }

    @Test fun valuesAreWrittenInTheAppsLanguageWithThePersonsRegionAndLatinDigits() {
        val lists = listOf(
            "de-AT" to "de-AT-u-nu-latn", "ja-JP,de-CH" to "de-CH-u-nu-latn", "en-GB" to "en-GB-u-nu-latn", "ja-JP" to "en-u-nu-latn",
            "bn-BD" to "bn-BD-u-nu-latn", "in-ID" to "id-ID-u-nu-latn", "pt-PT" to "pt-PT-u-nu-latn", "ar-EG,ru-RU" to "ru-RU-u-nu-latn",
        )
        assertEquals(lists, lists.map { (tags, _) -> tags to formatting(tags) })
    }

    @Test fun aNumberTakesTheLocalesSeparatorsAndLatinDigits() {
        val written = listOf("en-US", "de-DE", "fr-FR", "ru-RU", "bn-BD", "id-ID", "es-ES", "pt-BR").map { tag ->
            val formats = formats("$tag-u-nu-latn")
            listOf(tag, formats.number(1234567), formats.number(72.5, 2), formats.number(-5.25, 2), formats.number(100.0, 2), formats.point.toString())
        }
        assertEquals(listOf(
            listOf("en-US", "1,234,567", "72.5", "−5.25", "100", "."),
            listOf("de-DE", "1.234.567", "72,5", "−5,25", "100", ","),
            listOf("fr-FR", "1\u202F234\u202F567", "72,5", "−5,25", "100", ","),
            listOf("ru-RU", "1\u00A0234\u00A0567", "72,5", "−5,25", "100", ","),
            listOf("bn-BD", "12,34,567", "72.5", "−5.25", "100", "."),
            listOf("id-ID", "1.234.567", "72,5", "−5,25", "100", ","),
            listOf("es-ES", "1.234.567", "72,5", "−5,25", "100", ","),
            listOf("pt-BR", "1.234.567", "72,5", "−5,25", "100", ","),
        ), written)
    }

    // A field holds a point; a German reader sees a comma, and either separator they type reads back as a point.
    @Test fun aNumberFieldShowsThePersonsSeparatorOverAPoint() {
        val german = formats("de-DE-u-nu-latn")
        val english = formats("en-US-u-nu-latn")
        assertEquals(listOf("72,5", "72.5", "72.5", "−5"), listOf(german.shown("72.5"), german.typed("72,5"), german.typed("72.5"), german.shown("−5")))
        assertEquals(listOf("72.5", "72,5"), listOf(english.shown("72.5"), english.typed("72,5")))
    }

    @Test fun aDayIsWrittenInTheLocalesOrderAndWords() {
        val day = LocalDate.of(2026, 11, 3)
        val written = listOf("en-US", "en-GB", "de-DE", "fr-FR", "es-ES", "pt-BR", "ru-RU", "bn-BD", "id-ID").map { tag ->
            val formats = formats("$tag-u-nu-latn")
            listOf(tag, formats.date(day, "dMMMy"), formats.date(day, "EEEdMMM"), formats.date(day, "MMMM"), formats.date(day, "dMMMM"))
        }
        assertEquals(listOf(
            listOf("en-US", "Nov 3, 2026", "Tue, Nov 3", "November", "November 3"),
            listOf("en-GB", "3 Nov 2026", "Tue, 3 Nov", "November", "3 November"),
            listOf("de-DE", "3. Nov. 2026", "Di., 3. Nov.", "November", "3. November"),
            listOf("fr-FR", "3 nov. 2026", "mar. 3 nov.", "novembre", "3 novembre"),
            listOf("es-ES", "3 nov 2026", "mar, 3 nov", "noviembre", "3 de noviembre"),
            listOf("pt-BR", "3 de nov. de 2026", "ter., 3 de nov.", "novembro", "3 de novembro"),
            listOf("ru-RU", "3 нояб. 2026\u202Fг.", "вт, 3 нояб.", "ноябрь", "3 ноября"),
            listOf("bn-BD", "3 নভে, 2026", "মঙ্গল 3 নভে", "নভেম্বর", "3 নভেম্বর"),
            listOf("id-ID", "3 Nov 2026", "Sel, 3 Nov", "November", "3 November"),
        ), written)
    }

    @Test fun aClockTimeFollowsThePhonesHourSetting() {
        val time = LocalTime.of(21, 5)
        val written = listOf("en-US", "en-GB", "de-DE", "bn-BD").map { tag ->
            val formats = formats("$tag-u-nu-latn")
            listOf(tag, formats.time(time, hours24 = true), formats.time(time, hours24 = false))
        }
        assertEquals(listOf(
            listOf("en-US", "21:05", "9:05\u202FPM"),
            listOf("en-GB", "21:05", "9:05\u202Fpm"),
            listOf("de-DE", "21:05", "9:05\u202FPM"),
            listOf("bn-BD", "21:05", "9:05 PM"),
        ), written)
    }

    // A line that opens with a weekday takes the capital its language gives a sentence's start: French writes weekdays lowercase.
    @Test fun textOpeningALineTakesTheLanguagesCapital() {
        assertEquals(listOf("Today", "Heute", "Вчера", "আজ"), listOf("en" to "today", "de" to "heute", "ru" to "вчера", "bn" to "আজ").map { (tag, text) -> formats(tag).capitalized(text) })
        val french = formats("fr-FR-u-nu-latn")
        assertEquals(listOf("mardi", "Mardi"), french.date(LocalDate.of(2026, 11, 3), "EEEE").let { listOf(it, french.capitalized(it)) })
    }

    // A value that rounds to zero carries no sign, and a weight is written in one run of digits.
    @Test fun aRoundedZeroHasNoSignAndAMeasureIsNotGrouped() {
        val english = formats("en-US-u-nu-latn")
        assertEquals(listOf("0", "0", "0", "−0.1", "−0.01", "+0.5", "0"),
            listOf(english.number(-0.0, 2), english.number(-0.004, 2), english.number(-0.04, 1), english.number(-0.05, 1),
                english.number(-0.006, 2), english.number(0.5, 1, signed = true), english.number(0.0, 1, signed = true)))
        assertEquals(listOf("12,345", "12345", "12345.5"), listOf(english.number(12345), english.number(12345, grouped = false),
            english.number(12345.5, 2, grouped = false)))
    }

    // Spelled under the system's language, a number argument and a number value are written as that language writes them.
    @Test fun wordsWriteTheirNumbersInTheAppsLanguage() {
        val said = Words.Message(R.string.platform_words_joined, listOf(1234, Words.Message(R.string.platform_words_joined, listOf(Words.Number(-72.5, 2), Words.Date(LocalDate.of(2026, 11, 3), "dMMMy")))))
        val spelled = listOf("en-rUS", "de-rAT", "ja", "bn").map { qualifiers ->
            RuntimeEnvironment.setQualifiers(qualifiers)
            said.spelled()
        }
        assertEquals(listOf("1,234 · −72.5 · Nov 3, 2026", "1\u00A0234 · −72,5 · 3. Nov. 2026", "1,234 · −72.5 · Nov 3, 2026", "1,234 · −72.5 · 3 নভে, 2026"), spelled)
    }
}
