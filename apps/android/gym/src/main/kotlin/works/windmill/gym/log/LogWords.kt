package works.windmill.gym.log

import android.content.Context
import android.icu.text.DateIntervalFormat
import android.icu.util.DateInterval
import android.icu.util.TimeZone
import android.icu.util.ULocale
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import works.windmill.design.theme.isTablet
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.counted
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.words

// The days and times of the log in the order that the phone's language writes them, a year only where it is not this one,
// and every digit Latin, as it is everywhere in the app.
internal class LogDates(private val language: Locale, private val hasWholeDay: Boolean, private val today: LocalDate, private val zone: ZoneId) {
    private val hour = if (hasWholeDay) "Hm" else "hm"

    // Fri, Oct 23
    fun full(day: LocalDate): String = headed(written(day, "EEEMMMd"))

    // Oct 23
    fun short(day: LocalDate): String = written(day, "MMMd")

    // November 1
    fun wholeMonth(day: LocalDate): String = written(day, "MMMMd")

    // September
    fun month(first: LocalDate): String = written(first, "LLLL")

    // Sep
    fun shortMonth(first: LocalDate): String = headed(written(first, "LLL"))

    fun time(at: Instant): String = at.atZone(zone).format(pattern(hour))

    // Oct 23, where it is known by its instant alone.
    fun day(at: Instant): String = short(at.atZone(zone).toLocalDate())

    // 6:42 PM today, and Oct 23 before that.
    fun moment(at: Instant): String = if (at.atZone(zone).toLocalDate() == today) time(at) else day(at)

    // Fri, Oct 23 · 8:45–9:41 PM. One that went past midnight keeps the day it began on.
    fun span(from: Instant, to: Instant): String {
        val start = from.atZone(zone)
        val end = to.atZone(zone)
        val day = full(start.toLocalDate())
        val isWithin = start.toLocalDate() == end.toLocalDate() && start.offset == end.offset
        if (!isWithin) return "$day · ${time(from)} – ${time(to)}"

        val latin = Locale.Builder().setLocale(language).setUnicodeLocaleKeyword("nu", "latn").build()
        val format = DateIntervalFormat.getInstance(hour, ULocale.forLocale(latin))
        format.timeZone = TimeZone.getTimeZone(zone.id)

        return "$day · ${format.format(DateInterval(from.toEpochMilli(), to.toEpochMilli())).replace(SpacedDash, "–")}"
    }

    private fun written(day: LocalDate, parts: String) = day.format(pattern(if (day.year == today.year) parts else "y$parts"))

    private fun pattern(parts: String) = DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(language, parts), language)

    // What begins a line has a capital, in the languages too that write a day small.
    private fun headed(words: String) = words.replaceFirstChar { it.titlecase(language) }

    companion object {
        private val SpacedDash = Regex("[\\s\\u2009\\u202F]–[\\s\\u2009\\u202F]")

        fun hasWholeDay(context: Context) = DateFormat.is24HourFormat(context)
    }
}

@Composable
internal fun logDates(today: LocalDate): LogDates {
    val language = LocalConfiguration.current.locales[0]
    val context = LocalContext.current

    return remember(language, today) { LogDates(language, LogDates.hasWholeDay(context), today, ZoneId.systemDefault()) }
}

// Today, Yesterday, or Oct 23.
@Composable
internal fun LogDates.spokenDay(day: LocalDate, today: LocalDate): String = when (day) {
    today -> stringResource(R.string.log_today)
    today.minusDays(1) -> stringResource(R.string.log_yesterday)
    else -> short(day)
}

// 56m, and 1h 03m past the hour.
@Composable
internal fun workoutLength(minutes: Int): String {
    if (minutes < 60) return counted(R.plurals.short_workout, minutes)

    val hours = minutes / 60
    return pluralStringResource(R.plurals.long_workout, hours, "$hours", (minutes % 60).toString().padStart(2, '0'))
}

// What is said of a workout that no other device of its person has yet, by its symbol in the list and on its own page.
internal val onThisPhone: String
    @Composable get() = stringResource(if (isTablet) R.string.on_this_device else R.string.on_this_phone)

internal val notOnAccountYet: String
    @Composable get() = stringResource(if (isTablet) R.string.workout_not_on_account_on_device else R.string.workout_not_on_account)

// 97.5 × 5, which no line's end takes apart.
internal fun Lift.unbroken(numbers: Numbers): String = words(numbers).replace(' ', '\u00A0')

@Composable
internal fun DayWeight.words(numbers: Numbers): String = stringResource(R.string.kg_in_all, numbers.load(kg))

// What the plan held for a movement: plan 4 × 5 · 100, or plan 3 × 6–10 · 16–20 where its sets differ.
@Composable
internal fun Planned.words(numbers: Numbers): String? = when (this) {
    Planned.Untold -> null
    Planned.NotInPlan -> stringResource(R.string.not_in_plan)
    is Planned.Line -> stringResource(R.string.plan_of, scheme(sets, numbers))
}

@Composable
private fun scheme(sets: List<SetTarget>, numbers: Numbers): String {
    if (sets.isEmpty()) return stringResource(R.string.open_in_a_row)

    val reps = range(sets.mapNotNull { it.reps?.toDouble() }, sets.size, stringResource(R.string.max_in_a_row)) { "${it.toInt()}" }
    val loads = range(sets.mapNotNull(SetTarget::loadKg), sets.size, stringResource(R.string.last_time_in_a_row), numbers::load)
    val hasLoad = sets.any { it.loadKg != null }

    return "${sets.size} × $reps${if (hasLoad) " · $loads" else ""}"
}

// From the least to the most, or to what stands for those that name none.
private fun range(values: List<Double>, count: Int, open: String, write: (Double) -> String): String {
    val least = values.minOrNull() ?: return open
    val most = values.max()

    return when {
        values.size < count -> "${write(least)}–$open"
        least == most -> write(least)
        else -> "${write(least)}–${write(most)}"
    }
}

@Composable
internal fun OffPlan.words(numbers: Numbers): String = when (this) {
    is OffPlan.LoadOver -> stringResource(R.string.over_plan, numbers.load(kg))
    is OffPlan.LoadUnder -> stringResource(R.string.under_plan, numbers.load(kg))
    is OffPlan.RepsShort -> when (reps) {
        1 -> stringResource(R.string.one_rep_short)
        2 -> stringResource(R.string.two_reps_short)
        3 -> stringResource(R.string.three_reps_short)
        4 -> stringResource(R.string.four_reps_short)
        5 -> stringResource(R.string.five_reps_short)
        else -> counted(R.plurals.reps_short, reps)
    }
}
