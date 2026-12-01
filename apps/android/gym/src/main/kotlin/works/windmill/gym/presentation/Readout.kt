package works.windmill.gym.presentation

import androidx.annotation.StringRes
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.temporal.ChronoUnit
import kotlin.math.max
import works.windmill.gym.R
import works.windmill.gym.domain.sync.GymEstimate
import works.windmill.platform.R as PlatformR
import works.windmill.platform.i18n.Words

object Readout {
    private val spelledNumbers = listOf(R.string.gym_readout_zero, R.string.gym_readout_one, R.string.gym_readout_two,
        R.string.gym_readout_three, R.string.gym_readout_four, R.string.gym_readout_five, R.string.gym_readout_six,
        R.string.gym_readout_seven, R.string.gym_readout_eight, R.string.gym_readout_nine, R.string.gym_readout_ten)

    // On the ladder's own grid, trailing zeros dropped, with a real U+2212 minus, in the app's language.
    fun weight(kg: Double): Words {
        if (!kg.isFinite()) return Words.Plain("—")
        return Words.Number(Ladder.round(kg), fraction = 2)
    }

    fun effort(weightKg: Double, reps: Int): Words = Words.Message(R.string.gym_readout_set, listOf(weight(weightKg), reps))

    fun reps(count: Int): Words = Words.Counted(R.plurals.gym_readout_reps, count, listOf(count))

    // A rep target a routine declines to set is `max` — never a zero and never a blank.
    fun repsTarget(reps: Int?): Words = reps?.let { Words.Number(it) } ?: Words.Message(R.string.gym_readout_max)

    val open: Words = Words.Message(R.string.gym_readout_open)

    // One set as `{load} × {reps}`, with the nulls as their placeholders:
    // `100 × 5` · `100 × max` · `last × 5`.
    fun setScheme(set: SetTarget): Words = Words.Message(R.string.gym_readout_set,
        listOf(set.weightKg?.let(::weight) ?: Words.Message(R.string.gym_readout_last), repsTarget(set.reps)))

    // A scheme: `{n} × {reps or lo–hi} · {load or lo–hi}`, a one-set scheme included — `1 × 5 · 100`.
    // A column whose sets agree prints its one value; one whose sets disagree prints its range over
    // the named values with the placeholder as the high end — `5–max` when any set is max, `60–last`
    // when any set is last time's — and the load column is left off where no set names a load.
    fun scheme(sets: List<SetTarget>): Words {
        if (sets.isEmpty()) return open
        val load = loadColumn(sets) ?: return Words.Message(R.string.gym_readout_scheme, listOf(sets.size, repsColumn(sets)))
        return Words.Message(R.string.gym_readout_scheme_load, listOf(sets.size, repsColumn(sets), load))
    }

    // Coach review and the rack use the compact unit line.
    fun schemeKg(sets: List<SetTarget>): Words =
        if (sets.any { it.weightKg != null }) Words.Message(R.string.gym_readout_scheme_kg, listOf(scheme(sets))) else scheme(sets)

    // The basis a movement's load is read in: `kg total` on a barbell, `kg each` on two dumbbells.
    fun loadUnit(exercise: Exercise?): Words = loadUnit(exercise?.equipment, exercise?.loadCount ?: 1)

    fun loadUnit(equipment: String?, loadCount: Int): Words = Words.Message(when (equipment) {
        "dumbbell" -> if (loadCount == 2) R.string.gym_readout_kg_each else R.string.gym_readout_kg
        "barbell" -> R.string.gym_readout_kg_total
        "bodyweight" -> R.string.gym_readout_kg_added
        else -> R.string.gym_readout_kg
    })

    // A load with the basis it is read in: `60 kg each`.
    fun load(kg: Double, unit: Words): Words = Words.Message(R.string.gym_readout_scheme_unit, listOf(weight(kg), unit))

    fun scheme(sets: List<SetTarget>, exercise: Exercise?): Words {
        if (sets.none { it.weightKg != null }) return scheme(sets)
        return Words.Message(R.string.gym_readout_scheme_unit, listOf(scheme(sets), loadUnit(exercise)))
    }

    private fun repsColumn(sets: List<SetTarget>): Words {
        val named = sets.mapNotNull { it.reps }
        if (named.isEmpty()) return repsTarget(null)
        val low = named.min()
        if (sets.any { it.reps == null }) return Words.Message(R.string.gym_readout_reps_to_max, listOf(low))
        val high = named.max()
        if (low == high) return Words.Number(low)
        return range(Words.Number(low), Words.Number(high))
    }

    private fun loadColumn(sets: List<SetTarget>): Words? {
        val named = sets.mapNotNull { it.weightKg }.map(Ladder::round)
        if (named.isEmpty()) return null
        val low = named.min()
        if (sets.any { it.weightKg == null }) return Words.Message(R.string.gym_readout_load_to_last, listOf(weight(low)))
        val high = named.max()
        if (low == high) return weight(low)
        return range(weight(low), weight(high))
    }

    // From one value to another: `5–8`, `60–72.5`.
    fun range(low: Words, high: Words): Words = Words.Message(PlatformR.string.platform_words_range, listOf(low, high))

    // A clock time on the phone's own 24-hour or 12-hour setting.
    fun time(ms: Long, hours24: Boolean = true): Words = Words.Time(at(ms).toLocalTime(), hours24)

    val freeWorkout: Words = Words.Message(R.string.gym_readout_free_workout)

    // The shared readout states an estimate to a tenth.
    fun estimatedWeight(e1rm: Double): Words = weight(GymEstimate.stated(e1rm))

    fun e1rm(e1rm: Double): Words = Words.Message(R.string.gym_readout_e1rm, listOf(estimatedWeight(e1rm)))

    // Up to ten in words, past it in digits.
    fun spelledOut(count: Int): Words = spelledNumbers.getOrNull(count)?.let { Words.Message(it) } ?: Words.Number(count)

    fun date(ms: Long): Words = date(at(ms).toLocalDate())

    fun date(date: LocalDate): Words = Words.Date(date, "dMMMy")

    // A date with its year left to the reader.
    fun dayMonth(date: LocalDate): Words = Words.Date(date, "dMMM")

    fun loggedWhen(ms: Long, now: Long): Words {
        val zone = ZoneId.systemDefault()
        val then = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        if (then == today) return Words.Message(R.string.gym_readout_today_at, listOf(time(ms)))
        return day(ms)
    }

    // A day with its weekday: Sun 3 Nov.
    fun day(ms: Long): Words = Words.Date(at(ms).toLocalDate(), "EEEdMMM")

    fun shortDate(ms: Long, now: Long): Words {
        val at = at(ms).toLocalDate()
        if (at.year == at(now).year) return dayMonth(at)
        return date(at)
    }

    fun brief(ms: Long, now: Long): Words {
        val zone = ZoneId.systemDefault()
        val then = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
        if (then == Instant.ofEpochMilli(now).atZone(zone).toLocalDate()) return Words.Message(R.string.gym_readout_today)
        return shortDate(ms, now)
    }

    // A claim about the CALENDAR, not elapsed hours: both instants fall to their local date first.
    fun daysAgo(ms: Long, now: Long): Words {
        val zone = ZoneId.systemDefault()
        val then = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        val days = ChronoUnit.DAYS.between(then, today)
        if (days <= 0) return Words.Message(R.string.gym_readout_today)
        if (days == 1L) return Words.Message(R.string.gym_readout_yesterday)
        return Words.Counted(R.plurals.gym_readout_days_ago, days.toInt(), listOf(days))
    }

    fun clock(ms: Long): String {
        val total = max(0L, ms / 1000)
        val hours = total / 3600
        val minutes = (total % 3600) / 60
        val seconds = total % 60
        val head = if (hours > 0) "$hours:${pad(minutes.toInt())}" else minutes.toString()
        return head + ":" + pad(seconds.toInt())
    }

    fun lasted(ms: Long): Words {
        val minutes = max(1L, ms / 60_000)
        if (minutes < 60) return Words.Message(R.string.gym_readout_minutes_short, listOf(minutes))
        return Words.Message(R.string.gym_readout_hours_short, listOf(minutes / 60, pad((minutes % 60).toInt())))
    }

    fun sets(count: Int): Words = Words.Counted(R.plurals.gym_readout_sets, count, listOf(count))

    fun workouts(count: Int): Words = Words.Counted(R.plurals.gym_readout_workouts, count, listOf(count))

    // A movement's equipment in a word, `dumbbell` how this place counts dumbbells; a kind this build does not name reads as its own word.
    fun equipment(equipment: String, @StringRes dumbbell: Int = R.string.gym_equipment_dumbbells): Words = when (equipment) {
        "barbell" -> Words.Message(R.string.gym_equipment_barbell)
        "dumbbell" -> Words.Message(dumbbell)
        "machine" -> Words.Message(R.string.gym_equipment_machine)
        "cable" -> Words.Message(R.string.gym_equipment_cable)
        "bodyweight" -> Words.Message(R.string.gym_equipment_bodyweight)
        "kettlebell" -> Words.Message(R.string.gym_equipment_kettlebell)
        "other" -> Words.Message(R.string.gym_equipment_other)
        else -> Words.Plain(equipment.replaceFirstChar { it.titlecase() })
    }

    fun movement(exerciseId: String, catalog: List<Exercise>): String =
        catalog.firstOrNull { it.id == exerciseId }?.name ?: exerciseId

    private fun at(ms: Long): ZonedDateTime =
        Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault())

    private fun pad(value: Int): String = if (value < 10) "0$value" else value.toString()
}
