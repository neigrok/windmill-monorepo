package works.windmill.gym.log

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.WorkoutRefusal

// A log in memory, whose last day is a Friday. The library works its records out, and here a test says what they are.
class LogFake(
    private val program: ProgramFake,
    isEmpty: Boolean = false,
    private var isWhole: Boolean = true,
    private val unsent: Set<String> = emptySet(),
) : LogStore {
    val today: LocalDate = LocalDate.of(2026, 10, 23)

    // What a reader waits for.
    var held: CompletableDeferred<Unit>? = null

    // What the next acts are answered with, where that is not what they ask for.
    var refuses: WorkoutRefusal? = null
    var writes = true

    var log by mutableStateOf<Log>(Held(null))
        private set

    override val weights = WeightLimits(leastKg = 20, mostKg = 500, decimals = 2)

    private var workouts = emptyList<FinishedWorkout>()
    private var weighed = emptyList<DayWeight>()
    private val best get() = LogRow.Best(program.program.movement("back-squat") ?: program.squat, "legs", 129.5)

    init {
        if (!isEmpty) {
            workouts = listOf(legs(), upper(), closed()) + (4..45).map(::earlier)
            weighed = listOf(DayWeight(today, 82.4, at(today, 7, 30))) +
                listOf(82.6, 82.9, 83.1, 82.8, 83.4, 83.9, 84.2).mapIndexed { at, kg -> DayWeight(today.minusDays(9L * at + 6), kg, null) }
        }
        show()
    }

    // Three moments of the log: none that can be read, one that a reader waits for, and what stands.
    fun lose() {
        log = Held(null)
    }

    // A workout is over just now.
    fun finish() {
        workouts = listOf(legs()) + workouts
        show()
    }

    // The rest of it has come.
    fun complete() {
        isWhole = true
        show()
    }

    fun show() {
        log = Held(Moment(workouts, weighed))
    }

    private fun at(day: LocalDate, hour: Int, minute: Int): Instant = day.atTime(hour, minute).atZone(ZoneId.systemDefault()).toInstant()

    private fun workout(id: String, name: String?, day: LocalDate, minutes: Int, movements: List<FinishedMovement>): FinishedWorkout {
        val from = at(day, 17, 45)
        val sets = movements.flatMap { it.sets }
        val past = PastWorkout(id, name, day, from, from.plusSeconds(minutes * 60L), minutes, sets.size, isUnsent = id in unsent)
        return FinishedWorkout(past, sets.sumOf { it.set.lift.loadKg * it.set.lift.reps }, closedItself = false, movements)
    }

    private fun sets(of: String, vararg lifts: Lift) = lifts.mapIndexed { at, lift ->
        FinishedSet(LoggedSet("$of ${at + 1}", at + 1, lift, isSent = true), offPlan = null)
    }

    private fun legs(): FinishedWorkout {
        val squats = sets("squat", Lift(100.0, 5), Lift(105.0, 5), Lift(111.0, 5), Lift(100.0, 3)).toMutableList()
        squats[1] = squats[1].copy(offPlan = OffPlan.LoadOver(5.0))
        squats[2] = squats[2].copy(set = squats[2].set.copy(note = "Belt on, felt light"), offPlan = OffPlan.LoadOver(11.0))
        squats[3] = squats[3].copy(offPlan = OffPlan.RepsShort(2))

        return workout(
            "legs",
            "Lower B",
            today,
            56,
            listOf(
                FinishedMovement(program.squat, Planned.Line(List(4) { SetTarget(5, 100.0) }), squats),
                FinishedMovement(
                    program.curl,
                    Planned.Line(listOf(SetTarget(10, 40.0), SetTarget(8, 45.0), SetTarget())),
                    sets("curl", Lift(40.0, 10), Lift(45.0, 8), Lift(45.0, 7)),
                ),
                FinishedMovement(program.chinUp, Planned.NotInPlan, sets("chin-up", Lift(-10.0, 8), Lift(0.0, 5))),
            ),
        )
    }

    private fun upper() = workout(
        "upper",
        "Upper A",
        today.minusDays(3),
        63,
        listOf(FinishedMovement(program.press, Planned.Untold, sets("press", Lift(18.0, 10), Lift(20.0, 8)))),
    )

    private fun closed() = workout("closed", null, today.minusDays(5), 240, emptyList()).copy(closedItself = true)

    private fun earlier(at: Int): FinishedWorkout {
        val presses = FinishedMovement(program.press, Planned.Untold, sets("press $at", Lift(18.0, 10)))
        return workout("earlier $at", "Upper A", today.minusDays(4L * at), 48, listOf(presses))
    }

    private fun drawn(days: List<Pair<LocalDate, Double>>): Chart {
        val first = days.first().first
        val span = (today.toEpochDay() - first.toEpochDay()).toFloat()
        fun place(day: LocalDate) = (day.toEpochDay() - first.toEpochDay()) / span

        val months = generateSequence(first.withDayOfMonth(1).plusMonths(1)) { it.plusMonths(1) }.takeWhile { it <= today }
        return Chart(
            days.map { (day, kg) -> ChartDot(day, place(day), kg) },
            months.map { ChartMonth(it, place(it)) }.toList(),
            days.zipWithNext().filter { (a, b) -> b.first.toEpochDay() - a.first.toEpochDay() > 21 }.map { (a, b) -> ChartGap(a.first, b.first) },
            lowKg = days.minOf { it.second } - 1,
            middleKg = (days.minOf { it.second } + days.maxOf { it.second }) / 2,
            highKg = days.maxOf { it.second } + 1,
        )
    }

    private inner class Held(private val history: History?) : Log {
        override suspend fun read(): History? {
            held?.await()
            return history
        }
    }

    private inner class Moment(private val workouts: List<FinishedWorkout>, private val weighed: List<DayWeight>) : History {
        override val today = this@LogFake.today
        override val isWhole = this@LogFake.isWhole

        override fun page(count: Int): LogPage {
            val shown = workouts.take(30 * count)
            val hasOlder = shown.size < workouts.size
            val last = shown.lastOrNull()?.workout?.day
            val weights = weighed.filter { !hasOlder || last == null || it.day >= last }
            val days = (shown.map { it.workout.day } + weights.map { it.day }).distinct().sortedDescending().map { day ->
                val trained = shown.filter { it.workout.day == day }.flatMap { told ->
                    listOfNotNull(LogRow.Trained(told.workout, isBest = told.workout.id == "upper"), best.takeIf { it.workout == told.workout.id })
                }
                LogDay(day, trained + weights.filter { it.day == day }.map(LogRow::Weighed))
            }
            val month = LogDay(LocalDate.of(2026, 10, 1), listOf(LogRow.FullMonth(LocalDate.of(2026, 9, 1))))
            val all = if (shown.size > 3) days + month else days

            return LogPage(all.sortedByDescending { it.day }, hasOlder, workouts.size.takeIf { isWhole && !hasOlder && it > 0 })
        }

        override fun workout(id: String) = workouts.find { it.workout.id == id }

        override fun record(movement: String, window: ChartWindow): MovementRecord = when (movement) {
            program.squat.id -> squatRecord(window)
            // Too little for a chart, and a better one before the window.
            program.press.id -> {
                val best = Estimate(today.minusDays(3), Lift(20.0, 8), 25.3)
                MovementRecord(
                    Headline(isEstimated = true, 29.3, LocalDate.of(2026, 5, 2)),
                    Strength(2, listOf(EstimatedSet("upper", best, isBest = false)), chart = null, untoldBest = best),
                    listOf(RecordRow(Lift(22.0, 10), LocalDate.of(2026, 5, 2), isHeaviest = true)),
                )
            }
            program.curl.id -> MovementRecord(Headline(isEstimated = false, 45.0, today), strength = null, rows = emptyList())
            else -> MovementRecord.Nothing
        }

        private fun squatRecord(window: ChartWindow): MovementRecord {
            val lifts = listOf(100.0, 102.5, 101.0, 105.0, 104.0, 108.0, 107.0, 111.0)
            val weeks = if (window == ChartWindow.Recent) listOf(11, 10, 8, 7, 5, 3, 1, 0) else listOf(31, 27, 20, 16, 9, 6, 2, 0)
            val estimates = lifts.mapIndexed { at, kg ->
                val workout = if (at == lifts.lastIndex) "legs" else "squats $at"
                val estimate = Estimate(today.minusWeeks(weeks[at].toLong()), Lift(kg, 5), Math.round(kg * 11.6667) / 10.0)
                EstimatedSet(workout, estimate, isBest = at == lifts.lastIndex)
            }
            return MovementRecord(
                Headline(isEstimated = true, 129.5, today),
                Strength(12, estimates, drawn(estimates.map { it.estimate.day to it.estimate.kg }), untoldBest = null),
                listOf(
                    RecordRow(Lift(115.0, 1), LocalDate.of(2026, 9, 18), isHeaviest = true),
                    RecordRow(Lift(108.0, 5), LocalDate.of(2026, 10, 2), isHeaviest = false),
                    RecordRow(Lift(105.0, 5), LocalDate.of(2025, 12, 4), isHeaviest = false),
                ),
            )
        }

        override fun bodyweight(window: ChartWindow): Bodyweight {
            val days = weighed.sortedBy { it.day }
            return Bodyweight(weighed.firstOrNull(), weighed.drop(1), days.takeIf { it.size > 3 }?.map { it.day to it.kg }?.let(::drawn))
        }
    }

    private fun answered(act: () -> Unit): LogEnd {
        if (!writes) return LogEnd.NotWritten
        refuses?.let { return LogEnd.Refused(it) }

        act()
        show()
        return LogEnd.Done
    }

    override suspend fun weigh(day: LocalDate, kg: Double) = answered {
        weighed = (weighed.filter { it.day != day } + DayWeight(day, kg, null)).sortedByDescending { it.day }
    }

    override suspend fun deleteWeighIn(day: LocalDate) = answered { weighed = weighed.filter { it.day != day } }

    override suspend fun discard(workout: String) = answered { workouts = workouts.filter { it.workout.id != workout } }

    override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) = answered {
        changeSets(workout) { sets -> sets.map { if (it.set == opened) FinishedSet(opened.copy(lift = lift, note = note), offPlan = null) else it } }
    }

    override suspend fun deleteSet(workout: String, set: String) = answered {
        changeSets(workout) { sets -> sets.filter { it.set.id != set } }
    }

    private fun changeSets(workout: String, change: (List<FinishedSet>) -> List<FinishedSet>) {
        workouts = workouts.map { old ->
            if (old.workout.id != workout) return@map old

            val movements = old.movements.map { it.copy(sets = change(it.sets)) }.filter { it.sets.isNotEmpty() }
            old.copy(workout = old.workout.copy(countOfSets = movements.sumOf { it.sets.size }), movements = movements)
        }
    }

    override suspend fun keepMovement(change: MovementChange): LogEnd {
        val kept = program.save(RoutineSave(null, "unused", "Unused", emptyList(), listOf(change)))
        fun shown(movement: Movement) = if (movement.id == change.movement.id) change.movement else movement
        return if (kept != Kept.Made) {
            LogEnd.NotWritten
        } else {
            answered { workouts = workouts.map { old -> old.copy(movements = old.movements.map { it.copy(movement = shown(it.movement)) }) } }
        }
    }

    override suspend fun readAgain() = show()
}
