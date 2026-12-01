package works.windmill.gym.presentation

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import works.windmill.platform.R as PlatformR
import works.windmill.gym.R
import works.windmill.platform.i18n.Words
import works.windmill.platform.i18n.joined

object LogReadout {
    data class Row(val summary: SessionSummary, val named: Words, val said: Words, val time: Words?, val record: Boolean)
    data class Day(val date: LocalDate, val heading: Words, val entries: List<LogEntry>)
    data class Moment(val named: Words, val said: Words)
    data class Weight(val named: Words, val said: Words?, val time: Words?)

    fun days(entries: List<LogEntry>, nowMs: Long, zone: ZoneId): List<Day> =
        entries.groupBy { it.day(zone) }.map { (date, rows) -> Day(date, dayHeading(date, nowMs, zone), rows) }

    fun dayHeading(date: LocalDate, nowMs: Long, zone: ZoneId): Words {
        val today = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
        val name = when (date) {
            today -> Words.Message(R.string.gym_log_day_today)
            today.minusDays(1) -> Words.Message(R.string.gym_log_day_yesterday)
            else -> Words.Date(date, "EEEE")
        }
        val calendar = Words.Date(date, if (date.year == today.year) "dMMM" else "dMMMy")
        return Words.Message(PlatformR.string.platform_words_joined, listOf(name, calendar))
    }

    fun row(summary: SessionSummary, progress: StatsProgress?, nowMs: Long, zone: ZoneId, selectedMarker: Boolean = false): Row {
        val record = !selectedMarker && progress?.newBests?.any { it.sessionId == summary.id } == true
        val minutes = summary.finishedAtMs?.let { ((it - summary.startedAtMs) / 60_000).coerceAtLeast(0) }
        val duration = when {
            minutes == null -> Words.Plain("—")
            minutes == 0L -> Words.Message(R.string.gym_log_under_a_minute)
            minutes < 60 -> Words.Message(R.string.gym_log_minutes, listOf(minutes))
            else -> Words.Message(R.string.gym_log_hours, listOf(minutes / 60, (minutes % 60).toString().padStart(2, '0')))
        }
        val time = summary.startedAtMs.takeIf { it <= nowMs }?.let { Words.Time(Instant.ofEpochMilli(it).atZone(zone).toLocalTime(), hours24 = true) }
        return Row(summary, summary.plan?.routine?.let(Words::Plain) ?: Readout.freeWorkout, listOf(Readout.sets(summary.setCount), duration).joined()!!, time, record)
    }

    fun moment(moment: LogEntry.Moment, catalog: List<Exercise>, zone: ZoneId): Moment = when (moment) {
        is LogEntry.Moment.Best -> {
            val best = moment.best
            val date = moment.day(zone)
            val previousDate = Instant.ofEpochMilli(best.previousStartedAt).atZone(zone).toLocalDate()
            val since = Words.Date(previousDate, if (previousDate.year != date.year) "MMMMy" else if (previousDate.month == date.month) "dMMM" else "MMMM")
            Moment(Words.Message(R.string.gym_log_moment_best, listOf(Readout.movement(best.exerciseId, catalog))),
                Words.Message(R.string.gym_log_moment_best_detail, listOf(Readout.estimatedWeight(best.estimate), Readout.estimatedWeight(best.gain), since)))
        }
        is LogEntry.Moment.Month -> Moment(Words.Counted(R.plurals.gym_log_full_month, moment.weeks, listOf(moment.weeks)),
            Words.Message(R.string.gym_log_full_month_detail, listOf(Words.Date(moment.month.atDay(1), "MMMM"))))
    }

    // Before the first pull the earlier weigh-in in hand may not be the account's, so no change since is claimed.
    fun weight(weight: LogEntry.Weight, entries: List<WeighIn>, zone: ZoneId, complete: Boolean): Weight {
        val previous = if (!complete) null else entries.filter { it.date < weight.entry.date.withDayOfMonth(1) }.maxByOrNull { it.date }
        val change = previous?.let {
            val difference = weight.entry.weightKg - it.weightKg
            if (difference == 0.0) null else Words.Message(if (difference > 0) R.string.gym_log_weight_up else R.string.gym_log_weight_down,
                listOf(Bodyweight.kilograms(kotlin.math.abs(difference)), Words.Date(it.date, "MMMM")))
        }
        val time = weight.atMs?.let { Words.Time(Instant.ofEpochMilli(it).atZone(zone).toLocalTime(), hours24 = true) }
        return Weight(Words.Message(R.string.gym_readout_kilograms, listOf(Bodyweight.kilograms(weight.entry.weightKg))), change, time)
    }
}
