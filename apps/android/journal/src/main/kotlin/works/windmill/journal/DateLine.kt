package works.windmill.journal

import android.icu.text.DateFormat
import android.icu.util.TimeZone
import androidx.annotation.PluralsRes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import java.time.temporal.ChronoUnit
import java.util.Date
import java.util.Locale
import kotlin.math.roundToInt

// A page's day in capitals, with the names of its language in the order that it writes them: SAT 26 SEP. TalkBack hears
// the day in full.
@Composable
fun DateLine(day: LocalDate, modifier: Modifier = Modifier, heard: String = day.inFull()) {
    val language = LocalConfiguration.current.locales[0]
    val line = stringResource(
        R.string.date_line,
        day.written(DateFormat.ABBR_WEEKDAY, language),
        day.dayOfMonth.toString(),
        day.written(DateFormat.ABBR_MONTH, language),
    )

    Text(
        line.uppercase(language),
        modifier = modifier.semantics {
            heading()
            contentDescription = heard
        },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium,
    )
}

// 24 September 2026, in the order that the phone's language and country write it.
@Composable
fun LocalDate.inFull(): String = written(DateFormat.YEAR_MONTH_DAY, LocalConfiguration.current.locales[0])

// 24 September, with its year once that is not this one.
@Composable
fun LocalDate.inYear(year: Int): String {
    val parts = if (this.year == year) DateFormat.MONTH_DAY else DateFormat.YEAR_MONTH_DAY

    return written(parts, LocalConfiguration.current.locales[0])
}

// 29 MAY, with its year where the one around it is another.
@Composable
fun LocalDate.stamp(namedYear: Int?): String {
    val language = LocalConfiguration.current.locales[0]
    val day = "$dayOfMonth ${written(DateFormat.ABBR_MONTH, language).uppercase(language)}"

    return if (year == namedYear) day else "$day $year"
}

// 6 MO, to the nearest month, and in weeks where that is none.
@Composable
fun LocalDate.before(later: LocalDate): String {
    val whole = ChronoUnit.MONTHS.between(this, later)
    val sinceThen = ChronoUnit.DAYS.between(plusMonths(whole), later)
    val untilNext = ChronoUnit.DAYS.between(later, plusMonths(whole + 1))
    val months = (if (sinceThen >= untilNext) whole + 1 else whole).toInt()
    if (months >= 12) return counted(R.plurals.years_before, months / 12)
    if (months > 0) return counted(R.plurals.months_before, months)

    val weeks = (ChronoUnit.DAYS.between(this, later) / 7f).roundToInt()
    return counted(R.plurals.weeks_before, weeks.coerceAtLeast(1))
}

@Composable
private fun counted(@PluralsRes words: Int, count: Int) = pluralStringResource(words, count, count.toString())

// A number is written in Latin digits, as everywhere in the app.
private fun LocalDate.written(parts: String, language: Locale): String {
    val latin = Locale.Builder().setLocale(language).setUnicodeLocaleKeyword("nu", "latn").build()
    val format = DateFormat.getInstanceForSkeleton(parts, latin)
    format.timeZone = TimeZone.GMT_ZONE

    return format.format(Date.from(atTime(LocalTime.NOON).toInstant(ZoneOffset.UTC)))
}
