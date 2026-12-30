package works.windmill.gym.log

import android.icu.text.DateIntervalFormat
import android.icu.util.DateInterval
import android.icu.util.TimeZone
import android.icu.util.ULocale
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import java.time.Instant
import java.time.LocalDate
import java.util.Locale
import works.windmill.design.theme.isTablet
import works.windmill.design.words.Dates
import works.windmill.design.words.rememberDates
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.counted
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.words

// The days and times of the log, which say more of a day than the rest of the app does.
internal class LogDates(private val dates: Dates) {
    // Fri, Oct 23
    fun full(day: LocalDate): String = headed(dates.written(day, "EEEMMMd"))

    fun short(day: LocalDate): String = dates.short(day)

    // September
    fun month(first: LocalDate): String = dates.written(first, "LLLL")

    // Sep
    fun shortMonth(first: LocalDate): String = headed(dates.written(first, "LLL"))

    fun time(at: Instant): String = dates.time(at)

    @Composable
    fun spoken(day: LocalDate): String = dates.spoken(day)

    // Oct 23, where it is known by its instant alone.
    fun day(at: Instant): String = short(dates.day(at))

    // Fri, Oct 23, in the middle of a sentence.
    fun inSentence(at: Instant): String = dates.written(dates.day(at), "EEEMMMd")

    // 6:42 PM today, and Oct 23 before that.
    fun moment(at: Instant): String = if (dates.day(at) == dates.today) time(at) else day(at)

    // Fri, Oct 23 · 8:45–9:41 PM. One that went past midnight keeps the day it began on.
    fun span(from: Instant, to: Instant): String {
        val start = from.atZone(dates.zone)
        val end = to.atZone(dates.zone)
        val day = full(start.toLocalDate())
        val isWithin = start.toLocalDate() == end.toLocalDate() && start.offset == end.offset
        if (!isWithin) return "$day · ${time(from)} – ${time(to)}"

        val latin = Locale.Builder().setLocale(dates.language).setUnicodeLocaleKeyword("nu", "latn").build()
        val format = DateIntervalFormat.getInstance(dates.hour, ULocale.forLocale(latin))
        format.timeZone = TimeZone.getTimeZone(dates.zone.id)

        return "$day · ${format.format(DateInterval(from.toEpochMilli(), to.toEpochMilli())).replace(SpacedDash, "–")}"
    }

    // What begins a line has a capital, in the languages too that write a day small.
    private fun headed(words: String) = words.replaceFirstChar { it.titlecase(dates.language) }

    private companion object {
        val SpacedDash = Regex("[\\s\\u2009\\u202F]–[\\s\\u2009\\u202F]")
    }
}

@Composable
internal fun logDates(today: LocalDate): LogDates {
    val dates = rememberDates(today)

    return remember(dates) { LogDates(dates) }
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
