package works.windmill.gym.workout

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.text.format.DateFormat
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.clock
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.repsWords
import works.windmill.gym.routines.shortTarget

// What a receipt says, and how TalkBack reads it where the two are not alike.
internal class Said(val shown: String, val spoken: String = shown)

// 56 min · 15 sets · 4,978 kg, each as far as it is known.
@Composable
internal fun Receipt.facts(numbers: Numbers): String = listOfNotNull(
    minutes?.let { length(it) },
    counted(R.plurals.count_of_sets, countOfSets),
    volumeKg?.let { stringResource(R.string.kg_in_all, numbers.volume(it)) },
).joinToString(" · ")

// Every digit is Latin, as it is everywhere in the app.
@Composable
private fun length(minutes: Int): String {
    val language = LocalConfiguration.current.locales[0]
    val latin = Locale.Builder().setLocale(language).setUnicodeLocaleKeyword("nu", "latn").build()
    val parts = listOf(Measure(minutes / 60, MeasureUnit.HOUR), Measure(minutes % 60, MeasureUnit.MINUTE))

    return MeasureFormat.getInstance(latin, MeasureFormat.FormatWidth.SHORT)
        .formatMeasures(*parts.filter { it.number.toInt() > 0 }.ifEmpty { parts.takeLast(1) }.toTypedArray())
}

// Pull-up 12.5 × 8
@Composable
internal fun Record.words(numbers: Numbers): Said = when (kind) {
    RecordKind.OneRepMax -> Said("$movement ${stringResource(R.string.estimated_max, numbers.load(value))}")
    RecordKind.Heaviest -> Said("$movement ${lift.words(numbers)}", "$movement, ${lift.spoken(numbers)}")
    RecordKind.RepsAtLoad -> Said(
        stringResource(R.string.reps_at_load, movement, repsWords(lift.reps), numbers.load(lift.loadKg)),
    )
}

// Past 10 from Oct 15
@Composable
internal fun Record.past(numbers: Numbers, today: LocalDate): String =
    stringResource(R.string.past_best, numbers.load(before), day(beforeOn, today))

@Composable
private fun day(date: LocalDate, today: LocalDate): String {
    val language = LocalConfiguration.current.locales[0]
    val parts = if (date.year == today.year) "MMMd" else "yMMMd"

    return when (date) {
        today -> stringResource(R.string.today_in_a_row)
        today.minusDays(1) -> stringResource(R.string.yesterday_in_a_row)
        else -> date.format(DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(language, parts), language))
    }
}

@Composable
internal fun Lift.spoken(numbers: Numbers): String =
    "${stringResource(R.string.kilograms, numbers.load(loadKg))}, ${repsWords(reps)}"

@Composable
internal fun ReceiptLine.reading(numbers: Numbers): Said {
    if (lifted.isEmpty()) return Said(stringResource(R.string.not_started))

    val isStraight = lifted.distinct().size == 1
    val spoken = if (isStraight) {
        "${counted(R.plurals.count_of_sets, lifted.size)}, ${lifted.first().spoken(numbers)}"
    } else {
        lifted.map { it.spoken(numbers) }.joinToString("; ")
    }
    return Said(scheme(lifted.map { SetTarget(it.reps, it.loadKg) }, numbers), spoken)
}

@Composable
internal fun PlanChange.words(numbers: Numbers): String = when (this) {
    PlanChange.Added -> stringResource(R.string.added_to_plan)
    PlanChange.Removed -> stringResource(R.string.removed_from_plan)
    PlanChange.Moved -> stringResource(R.string.moved_in_plan)
    is PlanChange.OneSet -> "${stringResource(R.string.set_number, number)} · ${difference(numbers)}"
    is PlanChange.AllSets -> "${scheme(before, numbers)} → ${scheme(after, numbers)}"
    is PlanChange.Rest -> stringResource(R.string.rest_changed, restWords(before), restWords(after))
}

// The loads alone, where only they differ.
@Composable
private fun PlanChange.OneSet.difference(numbers: Numbers): String {
    val from = before.loadKg
    val to = after.loadKg
    if (from != null && to != null && before.reps == after.reps) return "${numbers.load(from)} → ${numbers.load(to)}"

    return "${shortTarget(before, numbers, times = " × ")} → ${shortTarget(after, numbers, times = " × ")}"
}

@Composable
private fun restWords(seconds: Int?): String = seconds?.let(::clock) ?: stringResource(R.string.default_in_a_row)

@Composable
internal fun Comparison.words(numbers: Numbers): String = when (this) {
    is Comparison.Planned -> stringResource(R.string.planned_as, scheme(sets, numbers))
    is Comparison.LastTime -> stringResource(R.string.last_time_was, scheme(sets.map { SetTarget(it.reps, it.loadKg) }, numbers))
}

// 4 × 5 · 100, or set by set where they differ: 12.5 × 8 › 10 × 8.
@Composable
private fun scheme(sets: List<SetTarget>, numbers: Numbers): String {
    if (sets.isEmpty()) return stringResource(R.string.open_in_a_row)
    if (sets.distinct().size > 1) return sets.map { shortTarget(it, numbers, times = " × ") }.joinToString(" › ")

    val alike = sets.first()
    val reps = alike.reps?.toString() ?: stringResource(R.string.max_in_a_row)
    return listOfNotNull("${sets.size} × $reps", alike.loadKg?.let(numbers::load)).joinToString(" · ")
}
