package works.windmill.app

import java.time.Instant
import java.time.LocalDate
import java.util.TimeZone
import works.windmill.core.Bodyweight as StoredBodyweight
import works.windmill.core.Chart as StoredChart
import works.windmill.core.ChartWindow as StoredWindow
import works.windmill.core.DatedSet as StoredSet
import works.windmill.core.DayWeight as StoredWeight
import works.windmill.core.EstimatedSet as StoredEstimate
import works.windmill.core.FinishedMovement as StoredMovement
import works.windmill.core.FinishedWorkout as StoredFinished
import works.windmill.core.Headline as StoredHeadline
import works.windmill.core.HeldGym
import works.windmill.core.HeldHistory
import works.windmill.core.Library
import works.windmill.core.LogPage as StoredPage
import works.windmill.core.LogRow as StoredRow
import works.windmill.core.MovementRecord as StoredRecord
import works.windmill.core.OffPlan as StoredOffPlan
import works.windmill.core.PastWorkout as StoredPast
import works.windmill.core.Planned as StoredPlanned
import works.windmill.core.Strength as StoredStrength
import works.windmill.core.bodyWeightLimits
import works.windmill.gym.log.Bodyweight
import works.windmill.gym.log.Chart
import works.windmill.gym.log.ChartDot
import works.windmill.gym.log.ChartGap
import works.windmill.gym.log.ChartMonth
import works.windmill.gym.log.ChartWindow
import works.windmill.gym.log.DayWeight
import works.windmill.gym.log.Estimate
import works.windmill.gym.log.EstimatedSet
import works.windmill.gym.log.FinishedMovement
import works.windmill.gym.log.FinishedSet
import works.windmill.gym.log.FinishedWorkout
import works.windmill.gym.log.Headline
import works.windmill.gym.log.History
import works.windmill.gym.log.LogDay
import works.windmill.gym.log.LogPage
import works.windmill.gym.log.LogRow
import works.windmill.gym.log.MovementRecord
import works.windmill.gym.log.OffPlan
import works.windmill.gym.log.PastWorkout
import works.windmill.gym.log.Planned
import works.windmill.gym.log.RecordRow
import works.windmill.gym.log.Strength
import works.windmill.gym.log.WeightLimits
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Program
import works.windmill.gym.workout.Lift

// The log in the phone's store, as one moment of the gym holds it. Its days are those of the zone the phone is in as they
// are read.
class StoredLog(
    private val held: HeldGym,
    private val program: Program,
    private val phone: PhoneDevice,
    private val lane: PhoneDevice.Lane,
    private val writes: GymWrites,
) : LogMoment {
    override suspend fun read(): History? {
        val read = lane.ask { it.history(held, TimeZone.getDefault().id) }
        phone.tell(read.turn)

        return read.history?.let { StoredHistory(it, program) }
    }

    override suspend fun weigh(day: LocalDate, kg: Double) =
        writes.write({ it.saveWeighIn(held, TimeZone.getDefault().id, "$day", kg) }, ::workoutRefusal)

    override suspend fun deleteWeighIn(day: LocalDate) = writes.write({ it.deleteWeighIn(held, "$day") }, ::workoutRefusal)
}

fun libraryWeights(): WeightLimits {
    Library.load()
    val limits = bodyWeightLimits()

    return WeightLimits(limits.leastKg.toInt(), limits.mostKg.toInt(), limits.decimals.toInt())
}

private class StoredHistory(private val held: HeldHistory, private val program: Program) : History {
    override val today: LocalDate = LocalDate.parse(held.today())
    override val isWhole = held.isWhole()

    override fun page(count: Int): LogPage = shownPage(held.log(count.toUInt()))

    override fun workout(id: String): FinishedWorkout? = held.workout(id)?.let(::shownFinished)

    override fun record(movement: String, window: ChartWindow): MovementRecord =
        held.record(movement, storedWindow(window))?.let(::shownRecord) ?: MovementRecord.Nothing

    override fun bodyweight(window: ChartWindow): Bodyweight = shownBodyweight(held.bodyweight(storedWindow(window)))

    // One that the gym no longer has is left with its id.
    private fun movement(id: String) = program.movement(id) ?: Movement(id, id, Equipment.Other)

    private fun shownPage(page: StoredPage) = LogPage(
        page.days.map { day -> LogDay(LocalDate.parse(day.day), day.rows.map(::shownRow)) },
        page.hasOlder,
        page.total?.toInt(),
    )

    private fun shownRow(row: StoredRow): LogRow = when (row) {
        is StoredRow.Workout -> LogRow.Trained(shownPast(row.workout), row.isBest)
        is StoredRow.Best -> LogRow.Best(movement(row.movement), row.workout, row.kg)
        is StoredRow.FullMonth -> LogRow.FullMonth(LocalDate.parse(row.firstDay))
        is StoredRow.Weight -> LogRow.Weighed(shownWeight(row.weight))
    }

    private fun shownFinished(finished: StoredFinished) = FinishedWorkout(
        shownPast(finished.workout),
        finished.volumeKg,
        finished.closedItself,
        finished.movements.map(::shownFinishedMovement),
    )

    private fun shownFinishedMovement(finished: StoredMovement) = FinishedMovement(
        movement(finished.id),
        when (val planned = finished.planned) {
            StoredPlanned.Untold -> Planned.Untold
            StoredPlanned.NotInPlan -> Planned.NotInPlan
            is StoredPlanned.Line -> Planned.Line(shownLine(planned.line).sets)
        },
        finished.sets.mapIndexed { at, set -> FinishedSet(shownSet(at + 1, set.set), set.offPlan?.let(::shownOffPlan)) },
    )
}

private fun storedWindow(window: ChartWindow) = when (window) {
    ChartWindow.Recent -> StoredWindow.RECENT
    ChartWindow.All -> StoredWindow.ALL
}

private fun shownPast(past: StoredPast) = PastWorkout(
    past.id,
    past.name,
    LocalDate.parse(past.day),
    Instant.ofEpochMilli(past.startedAtMs),
    Instant.ofEpochMilli(past.finishedAtMs),
    past.minutes.toInt(),
    past.setCount.toInt(),
    past.isUnsent,
)

private fun shownWeight(weight: StoredWeight) =
    DayWeight(LocalDate.parse(weight.day), weight.kg, weight.atMs?.let(Instant::ofEpochMilli))

private fun shownOffPlan(offPlan: StoredOffPlan): OffPlan = when (offPlan) {
    is StoredOffPlan.LoadOver -> OffPlan.LoadOver(offPlan.kg)
    is StoredOffPlan.LoadUnder -> OffPlan.LoadUnder(offPlan.kg)
    is StoredOffPlan.RepsShort -> OffPlan.RepsShort(offPlan.reps.toInt())
}

private fun shownRecord(record: StoredRecord) = MovementRecord(
    headline = when (val headline = record.headline) {
        is StoredHeadline.Estimated -> shownDated(headline.set).let { Headline(isEstimated = true, it.kg, it.day) }
        is StoredHeadline.Heaviest -> Headline(isEstimated = false, headline.set.loadKg, LocalDate.parse(headline.set.day))
        null -> null
    },
    strength = record.strength?.let(::shownStrength),
    rows = record.rows.map { RecordRow(Lift(it.set.loadKg, it.set.reps.toInt()), LocalDate.parse(it.set.day), it.isHeaviest) },
)

private fun shownStrength(strength: StoredStrength) = Strength(
    strength.workoutCount.toInt(),
    strength.estimates.map(::shownEstimate),
    strength.chart?.let(::shownChart),
    strength.untoldBest?.let(::shownDated),
)

private fun shownDated(set: StoredSet) = Estimate(
    LocalDate.parse(set.day),
    Lift(set.loadKg, set.reps.toInt()),
    // Each set the library names in a record's strength has one.
    set.estimateKg ?: set.loadKg,
)

private fun shownEstimate(estimate: StoredEstimate) = EstimatedSet(
    estimate.workout,
    shownDated(estimate.set),
    estimate.isBest,
)

private fun shownBodyweight(bodyweight: StoredBodyweight) = Bodyweight(
    bodyweight.latest?.let(::shownWeight),
    bodyweight.earlier.map(::shownWeight),
    bodyweight.chart?.let(::shownChart),
)

private fun shownChart(chart: StoredChart) = Chart(
    chart.dots.map { ChartDot(LocalDate.parse(it.day), it.place.toFloat(), it.kg) },
    chart.months.map { ChartMonth(LocalDate.parse(it.firstDay), it.place.toFloat()) },
    chart.gaps.map { ChartGap(LocalDate.parse(it.after), LocalDate.parse(it.before)) },
    chart.lowKg,
    chart.middleKg,
    chart.highKg,
)
