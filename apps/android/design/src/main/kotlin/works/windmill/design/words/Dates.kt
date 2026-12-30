package works.windmill.design.words

import android.content.Context
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import works.windmill.design.R

// Days and times in the order that the phone's language writes them, a year only where it is not this one, and every
// digit Latin, as it is everywhere in the app.
class Dates(val language: Locale, hasWholeDay: Boolean, val today: LocalDate, val zone: ZoneId) {
    // The parts of a time, by the clock that the phone shows.
    val hour = if (hasWholeDay) "Hm" else "hm"

    // Oct 23
    fun short(day: LocalDate): String = written(day, "MMMd")

    // Oct 23, 2030
    fun withYear(day: LocalDate): String = day.format(pattern("yMMMd"))

    // November 1
    fun wholeMonth(day: LocalDate): String = written(day, "MMMMd")

    fun time(at: Instant): String = at.atZone(zone).format(pattern(hour))

    // The day of the calendar on which it was here.
    fun day(at: Instant): LocalDate = at.atZone(zone).toLocalDate()

    fun written(day: LocalDate, parts: String): String = day.format(pattern(if (day.year == today.year) parts else "y$parts"))

    private fun pattern(parts: String) = DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(language, parts), language)

    // Today, Yesterday, or Oct 23.
    @Composable
    fun spoken(day: LocalDate): String = when (day) {
        today -> stringResource(R.string.today)
        today.minusDays(1) -> stringResource(R.string.yesterday)
        else -> short(day)
    }

    companion object {
        fun hasWholeDay(context: Context) = DateFormat.is24HourFormat(context)
    }
}

@Composable
fun rememberDates(today: LocalDate, zone: ZoneId = ZoneId.systemDefault()): Dates {
    val language = LocalConfiguration.current.locales[0]
    val context = LocalContext.current

    return remember(language, today, zone) { Dates(language, Dates.hasWholeDay(context), today, zone) }
}
