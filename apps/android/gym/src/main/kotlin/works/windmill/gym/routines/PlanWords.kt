package works.windmill.gym.routines

import android.icu.text.DisplayContext
import android.icu.text.MeasureFormat
import android.icu.text.RelativeDateTimeFormatter
import android.icu.text.RelativeDateTimeFormatter.RelativeDateTimeUnit
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.icu.util.ULocale
import androidx.annotation.DrawableRes
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import java.util.Locale
import works.windmill.design.R as Design
import works.windmill.gym.R

// One thing a plan says, behind its symbol where it has one.
class Fact(val words: String, @DrawableRes val symbol: Int? = null)

// What a movement of a routine aims at, as its row says it and as TalkBack reads it.
class PlanWords(val facts: List<Fact>, val spoken: String)

@Composable
internal fun planWords(line: PlanLine, movement: Movement?, numbers: Numbers): PlanWords {
    val sets = line.sets
    val plan = when {
        sets.isEmpty() -> listOf(Fact(stringResource(R.string.open_plan)))
        sets.distinct().size > 1 -> listOf(Fact(sets.map { shortTarget(it, numbers) }.joinToString(" › ")))
        else -> listOfNotNull(
            Fact(counted(R.plurals.count_of_sets, sets.size), Design.drawable.repeat),
            Fact(repsWords(sets.first().reps), Design.drawable.tag),
            sets.first().loadKg?.let { Fact(loadWords(it, movement, numbers), Design.drawable.monitor_weight) },
        )
    }
    val rest = line.restSeconds

    return PlanWords(
        facts = plan + listOfNotNull(rest?.let { Fact(clock(it), Design.drawable.timer) }),
        spoken = (plan.map(Fact::words) + listOfNotNull(rest?.let { stringResource(R.string.rest_of, spokenClock(it)) }))
            .joinToString(", "),
    )
}

@Composable
internal fun counted(@PluralsRes sentence: Int, count: Int): String = pluralStringResource(sentence, count, count.toString())

// today, yesterday, 3 days ago: as the phone's language says it inside a sentence, and in Latin digits.
@Composable
internal fun daysAgo(days: Int): String {
    val language = LocalConfiguration.current.locales[0]
    val latin = Locale.Builder().setLocale(language).setUnicodeLocaleKeyword("nu", "latn").build()
    val format = RelativeDateTimeFormatter.getInstance(
        ULocale.forLocale(latin),
        null,
        RelativeDateTimeFormatter.Style.LONG,
        DisplayContext.CAPITALIZATION_FOR_MIDDLE_OF_SENTENCE,
    )

    return format.format(-days.toDouble(), RelativeDateTimeUnit.DAY)
}

// 100 × 5 · 8 days ago, and 8 reps · today where nothing but the body was lifted. No line's end takes the set apart.
@Composable
internal fun LastSet.words(equipment: Equipment, numbers: Numbers): String {
    val isBodyAlone = equipment == Equipment.Bodyweight && loadKg == 0.0
    val lifted = if (isBodyAlone) repsWords(reps) else "${numbers.load(loadKg)} × $reps"

    return "${lifted.replace(' ', '\u00A0')} · ${daysAgo(trained.days)}"
}

@Composable
internal fun repsWords(reps: Int?): String =
    if (reps == null) stringResource(R.string.max_reps) else counted(R.plurals.count_of_reps, reps)

// A set among others that differ from it: 16×10, last×max.
@Composable
internal fun shortTarget(set: SetTarget, numbers: Numbers, times: String = "×"): String {
    val load = set.loadKg?.let(numbers::load) ?: stringResource(R.string.last_time_in_a_row)
    val reps = set.reps?.toString() ?: stringResource(R.string.max_in_a_row)

    return "$load$times$reps"
}

@Composable
private fun loadWords(kg: Double, movement: Movement?, numbers: Numbers): String {
    if (movement?.equipment == Equipment.Bodyweight && kg == 0.0) return stringResource(R.string.bodyweight_alone)

    return "${numbers.load(kg)} ${stringResource(loadUnit(movement?.equipment, movement?.isPair == true))}"
}

// What a load of it is counted in.
@StringRes
internal fun loadUnit(equipment: Equipment?, isPair: Boolean): Int = when (equipment) {
    Equipment.Barbell -> R.string.kg_total
    Equipment.Dumbbell -> if (isPair) R.string.kg_each else R.string.kg
    Equipment.Bodyweight -> R.string.kg_added
    Equipment.Machine, Equipment.Cable, Equipment.Kettlebell, Equipment.Other, null -> R.string.kg
}

@StringRes
internal fun equipmentName(equipment: Equipment, isPair: Boolean = true): Int = when (equipment) {
    Equipment.Barbell -> R.string.barbell
    Equipment.Dumbbell -> if (isPair) R.string.dumbbells else R.string.one_dumbbell
    Equipment.Bodyweight -> R.string.bodyweight
    Equipment.Machine -> R.string.machine
    Equipment.Cable -> R.string.cable
    Equipment.Kettlebell -> R.string.kettlebell
    Equipment.Other -> R.string.other_equipment
}

@DrawableRes
internal fun equipmentSymbol(equipment: Equipment): Int = when (equipment) {
    Equipment.Barbell -> Design.drawable.fitness_center
    Equipment.Dumbbell, Equipment.Kettlebell -> Design.drawable.exercise
    Equipment.Bodyweight, Equipment.Machine, Equipment.Cable, Equipment.Other -> Design.drawable.accessibility_new
}

// What to type for the load, where the equipment makes it plain.
@StringRes
internal fun loadHelp(equipment: Equipment, isPair: Boolean): Int? = when (equipment) {
    Equipment.Barbell -> R.string.help_barbell
    Equipment.Dumbbell -> if (isPair) R.string.help_two_dumbbells else R.string.help_one_dumbbell
    Equipment.Bodyweight -> R.string.help_bodyweight
    Equipment.Machine, Equipment.Cable, Equipment.Kettlebell -> R.string.help_external
    Equipment.Other -> null
}

// 1:30, and 1:02:05 past the hour.
internal fun clock(seconds: Int): String {
    val minutes = seconds / 60 % 60
    val hours = seconds / 3600
    val end = (seconds % 60).toString().padStart(2, '0')

    return if (hours == 0) "$minutes:$end" else "$hours:${minutes.toString().padStart(2, '0')}:$end"
}

// 1 minute 30 seconds, as a person would say it.
@Composable
internal fun spokenClock(seconds: Int): String {
    val parts = listOf(
        Measure(seconds / 3600, MeasureUnit.HOUR),
        Measure(seconds / 60 % 60, MeasureUnit.MINUTE),
        Measure(seconds % 60, MeasureUnit.SECOND),
    )
    val format = MeasureFormat.getInstance(LocalConfiguration.current.locales[0], MeasureFormat.FormatWidth.WIDE)

    return format.formatMeasures(*parts.filter { it.number.toInt() > 0 }.ifEmpty { parts.takeLast(1) }.toTypedArray())
}
