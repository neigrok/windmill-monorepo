package works.windmill.platform.i18n

import android.content.Context
import android.content.res.Configuration
import android.content.res.Resources
import android.icu.math.BigDecimal
import android.icu.text.DateFormat
import android.icu.text.DecimalFormatSymbols
import android.icu.text.NumberFormat
import android.icu.util.TimeZone
import android.os.LocaleList
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneOffset
import java.util.Date
import java.util.Locale
import kotlin.math.abs
import kotlin.math.pow

// The language the app speaks: the first of the person's languages it ships, matched by language alone, else English.
// The per-app language Android 13 and later offers stands first in that list, so it is the person's choice when made.
object AppLanguage {
    // English first: the source and the fallback. The same eight stand in res/xml/locales_config.xml, which the build
    // reads for its locale filters; TranslationsTests holds the config, this list and the translation folders together.
    val shipped: List<Locale> = listOf("en", "de", "es", "fr", "pt", "ru", "bn", "id").map(Locale::forLanguageTag)

    fun of(languages: LocaleList): Locale {
        val person = spoken(languages) ?: return shipped.first()
        return shipped.first { it.sameLanguage(person) }
    }

    // The locale values are written in: the app's language with the person's region when they speak it, Latin digits always.
    fun formatting(languages: LocaleList): Locale {
        val person = spoken(languages)
        return Locale.Builder().setLanguage(of(languages).language).setRegion(person?.country.orEmpty())
            .setUnicodeLocaleKeyword("nu", "latn").build()
    }

    // The app's resources in the person's own locale it speaks (de-AT, en-XA), so a plural picks its category in the
    // app's language even where the system's first language is one the app does not ship.
    fun resources(context: Context): Resources {
        val configuration = Configuration(context.resources.configuration)
        configuration.setLocale(spoken(configuration.locales) ?: shipped.first())
        return context.createConfigurationContext(configuration).resources
    }

    private fun spoken(languages: LocaleList): Locale? =
        (0 until languages.size()).map(languages::get).firstOrNull { person -> shipped.any { it.sameLanguage(person) } }

    // Android names Indonesian by its legacy code `in`, the JVM and BCP 47 by `id`: one language either way.
    private fun Locale.sameLanguage(other: Locale): Boolean = code() == other.code()

    private fun Locale.code(): String = if (language == "in") "id" else language
}

// How the app writes a value in its language: numbers, days and clock times, in `AppLanguage.formatting`'s locale.
class Formats(val locale: Locale) {
    constructor(context: Context) : this(AppLanguage.formatting(context.resources.configuration.locales))

    // The decimal separator a person of this locale writes.
    val point: Char get() = DecimalFormatSymbols.getInstance(locale).decimalSeparator

    // A number field holds a point and shows the person's own separator; what they type reads back as a point, and a
    // typed point or comma reads as a decimal either way.
    fun shown(field: String): String = field.replace('.', point)

    fun typed(text: String): String = text.replace(point, '.')

    // At most `fraction` decimals with trailing zeros dropped, the locale's separators and a real U+2212 minus. A value
    // that rounds to zero carries no sign; `signed` writes a plus before a positive number; `grouped` off leaves a
    // measure such as a weight in one run of digits, as 12345 kg.
    fun number(value: Number, fraction: Int = 0, signed: Boolean = false, grouped: Boolean = true): String {
        val format = NumberFormat.getNumberInstance(locale)
        format.maximumFractionDigits = fraction
        format.roundingMode = BigDecimal.ROUND_HALF_UP
        format.isGroupingUsed = grouped
        val rounded = value.toDouble().let { it.isFinite() && abs(it) * 10.0.pow(fraction) < 0.5 }
        val written = format.format(if (rounded) 0 else value).replace('-', '−')
        if (signed && !rounded && value.toDouble() > 0) return "+$written"
        return written
    }

    // A day from a Unicode date skeleton, in the locale's own order and words: "dMMMy" is 3 Nov 2026 in en-GB, Nov 3, 2026 in en-US.
    fun date(date: LocalDate, skeleton: String): String = written(skeleton, date.atStartOfDay())

    // A clock time on the phone's 24-hour or 12-hour setting.
    fun time(time: LocalTime, hours24: Boolean): String = written(if (hours24) "Hm" else "hm", time.atDate(LocalDate.of(1970, 1, 1)))

    // Text that opens a line, its first letter capitalised as the app's language does.
    fun capitalized(text: String): String = text.replaceFirstChar { it.titlecase(locale) }

    private fun written(skeleton: String, at: LocalDateTime): String {
        val format = DateFormat.getInstanceForSkeleton(skeleton, locale)
        format.timeZone = TimeZone.GMT_ZONE
        return format.format(Date.from(at.toInstant(ZoneOffset.UTC)))
    }
}

@Composable
fun formats(): Formats {
    val configuration = LocalConfiguration.current
    return remember(configuration) { Formats(AppLanguage.formatting(configuration.locales)) }
}
