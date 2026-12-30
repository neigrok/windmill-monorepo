package works.windmill.app

import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.gym.log.ChartWindow
import works.windmill.gym.log.DayWeight
import works.windmill.gym.log.Headline
import works.windmill.gym.log.History
import works.windmill.gym.log.LogEnd
import works.windmill.gym.log.LogRow
import works.windmill.gym.log.LogStore
import works.windmill.gym.log.MovementRecord
import works.windmill.gym.log.OffPlan
import works.windmill.gym.log.Planned
import works.windmill.gym.log.RecordRow
import works.windmill.gym.log.WeightLimits
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.routines.Training
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutStore

// Over the library and a store of its own, as in the app.
class LogKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    private inner class Opened(scope: CoroutineScope) {
        private val device = phoneDevice(phone.root)
        val store = UnsteadyGym(StoredGym(device))
        val keeper = GymKeeper(
            store,
            StoredGymCoach(device),
            LibraryRules,
            LibraryWorkoutRules(device),
            ::libraryWeights,
            NothingOutside,
            { sharesNothing(scope) },
            scope,
        )

        val gym get() = checkNotNull(keeper.gym)
        val log: LogStore get() = checkNotNull(gym.logs).work.store
        private val rack: WorkoutStore get() = checkNotNull(gym.workouts).work.store

        suspend fun history(): History = checkNotNull(checkNotNull(gym.logs).log.read())

        suspend fun rows() = history().page(1).days.flatMap { day ->
            day.rows.map { row ->
                when (row) {
                    is LogRow.Trained -> "${row.workout.name}, ${row.workout.countOfSets} sets"
                    is LogRow.Best -> "best ${row.movement.name}, ${row.kg}"
                    is LogRow.FullMonth -> "all of ${row.firstDay}"
                    is LogRow.Weighed -> "${row.weight.kg} kg"
                }
            }
        }

        // Three sets of a day with one movement, and another that is added under way. Answers the workout's id.
        suspend fun train(): String {
            val squats = PlanLine("back-squat", List(2) { SetTarget(reps = 5, loadKg = 80.0) }, restSeconds = 90)
            val routine = checkNotNull(keeper.newRoutineId())
            assertEquals(Kept.Made, keeper.save(RoutineSave(null, routine, "Big day", listOf(squats), emptyList())))
            val id = (rack.start(routine) as Outcome.Made).workout

            rack.log(id, NewSet("back-squat", 1, Lift(85.0, 5)), movesOn = false)
            rack.log(id, NewSet("back-squat", 2, Lift(80.0, 3)), movesOn = false)
            rack.add(id, checkNotNull(gym.program.movement("deadlift")), isNew = false)
            rack.log(id, NewSet("deadlift", 1, Lift(120.0, 20)), movesOn = false)
            assertEquals(Outcome.Made(id), rack.finish(id))

            return id
        }
    }

    private suspend fun CoroutineScope.opened(): Opened {
        val opened = Opened(this)
        opened.keeper.look()
        coroutineContext.job.children.forEach { it.join() }

        return opened
    }

    @Test
    fun `a finished workout is found in the log when the app is opened again, and its sets are put right there`() = runBlocking {
        val id = opened().train()

        val opened = opened()
        assertEquals(listOf("Big day, 3 sets"), opened.rows())
        val finished = checkNotNull(opened.history().workout(id))
        val (squats, deadlifts) = finished.movements
        val plan = Planned.Line(List(2) { SetTarget(reps = 5, loadKg = 80.0) })
        assertEquals(listOf(plan, Planned.Line(emptyList())), finished.movements.map { it.planned })
        assertEquals(listOf(OffPlan.LoadOver(5.0), OffPlan.RepsShort(2)), squats.sets.map { it.offPlan })
        assertEquals(listOf(listOf(1, 2), listOf(1)), finished.movements.map { movement -> movement.sets.map { it.set.number } })
        assertEquals(listOf("Back Squat", "Deadlift"), finished.movements.map { it.movement.name })
        assertEquals(listOf(3065.0, 1, false), finished.run { listOf(volumeKg, workout.minutes, closedItself) })

        val (first, second) = squats.sets.map { it.set }
        assertEquals(LogEnd.Done, opened.log.fix(id, second, Lift(80.0, 5), "Slow"))
        assertEquals(LogEnd.Refused(WorkoutRefusal.SetChanged), opened.log.fix(id, second, Lift(80.0, 4), ""))
        assertEquals(LogEnd.Refused(WorkoutRefusal.Lift), opened.log.fix(id, first, Lift(80.0, 0), ""))
        assertEquals(LogEnd.Done, opened.log.deleteSet(id, deadlifts.sets.single().set.id))
        val sets = opened().history().workout(id)?.movements?.single()?.sets.orEmpty()
        assertEquals(listOf(first, second.copy(lift = Lift(80.0, 5), note = "Slow")), sets.map { it.set })
        assertEquals(listOf(OffPlan.LoadOver(5.0), null), sets.map { it.offPlan })

        assertEquals(LogEnd.Done, opened.log.discard(id))
        assertEquals(LogEnd.Done, opened.log.discard(id))
        assertNull(opened.history().workout(id))
        assertEquals(emptyList<String>(), opened().rows())
    }

    @Test
    fun `a movement's record is of what the log holds, and the movement is renamed from there`() = runBlocking {
        val opened = opened()
        val id = opened.train()
        val today = opened.history().today

        val squat = opened.history().record("back-squat", ChartWindow.Recent)
        assertEquals(Headline(isEstimated = true, 99.2, today), squat.headline)
        assertEquals(listOf(id to true), squat.strength?.estimates?.map { it.workout to it.isBest })
        assertEquals(listOf(1, null, null), squat.strength?.run { listOf(countOfWorkouts, chart, untoldBest) })
        assertEquals(listOf(RecordRow(Lift(85.0, 5), today, isHeaviest = true)), squat.rows)
        val deadlift = MovementRecord(Headline(isEstimated = false, 120.0, today), strength = null, rows = emptyList())
        assertEquals(deadlift, opened.history().record("deadlift", ChartWindow.All))
        assertEquals(MovementRecord.Nothing, opened.history().record("bench-press", ChartWindow.All))
        assertEquals(setOf("back-squat", "deadlift"), opened.gym.program.foremost.take(2).map { it.id }.toSet())

        val program = opened.gym.program
        val trainedToday = LastTrained.DaysAgo(0)
        val lastSets = listOf(LastSet(80.0, 3, trainedToday), LastSet(120.0, 20, trainedToday), null)
        assertEquals(lastSets, listOf("back-squat", "deadlift", "bench-press").map(program::lastSet))
        assertEquals(listOf(Training(id, today, countOfSets = 3, countOfMovements = 2)), program.trainings(program.routines.single().id))

        val kept = checkNotNull(opened.gym.program.movement("back-squat"))
        val renamed = MovementChange(kept, kept.copy(name = "Big squat"))
        assertEquals(LogEnd.Done, opened.log.keepMovement(renamed))
        assertEquals(LogEnd.Refused(WorkoutRefusal.PlanChanged), opened.log.keepMovement(renamed))
        assertEquals("Big squat", opened.history().workout(id)?.movements?.first()?.movement?.name)
    }

    @Test
    fun `a day has one weigh-in, which is found when the app is opened again`() = runBlocking {
        val opened = opened()
        val today = opened.history().today
        val before = today.minusDays(1)
        assertEquals(WeightLimits(leastKg = 20, mostKg = 400, decimals = 2), opened.log.weights)

        assertEquals(LogEnd.Done, opened.log.weigh(today, 82.4))
        assertEquals(LogEnd.Done, opened.log.weigh(before, 82.0))
        assertEquals(LogEnd.Done, opened.log.weigh(before, 82.75))
        assertEquals(LogEnd.Refused(WorkoutRefusal.Other), opened.log.weigh(before, 19.0))
        assertEquals(LogEnd.Refused(WorkoutRefusal.Other), opened.log.weigh(today.plusDays(2), 82.0))

        val after = opened()
        assertEquals(listOf("82.4 kg", "82.75 kg"), after.rows())
        val bodyweight = after.history().bodyweight(ChartWindow.Recent)
        assertEquals(listOf(DayWeight(before, 82.75, at = null)), bodyweight.earlier)
        assertEquals(listOf(before, today), bodyweight.chart?.dots?.map { it.day })
        assertTrue(bodyweight.latest?.at != null)

        assertEquals(LogEnd.Done, after.log.deleteWeighIn(today))
        assertEquals(LogEnd.Done, after.log.deleteWeighIn(today))
        assertEquals(listOf("82.75 kg"), opened().rows())
    }

    @Test
    fun `an act that nobody can tell the end of is done if the log says so`() = runBlocking {
        val opened = opened()
        val id = opened.train()
        val today: LocalDate = opened.history().today
        val (first, second) = checkNotNull(opened.history().workout(id)).movements.first().sets.map { it.set }
        val acts = listOf<suspend (LogStore) -> LogEnd>(
            { it.weigh(today, 80.0) },
            { it.deleteWeighIn(today) },
            { it.fix(id, first, Lift(90.0, 5), "") },
            { it.deleteSet(id, second.id) },
            { it.discard(id) },
        )

        opened.store.end = GymEnd.NotKnown
        val ends = acts.map { act ->
            opened.store.writes = false
            val unwritten = act(opened.log)
            opened.store.writes = true
            unwritten to act(opened.log)
        }

        val written = LogEnd.NotWritten to LogEnd.Done
        assertEquals(listOf(written, written, written, written, written), ends)
    }

    @Test
    fun `the log is not told from before a write that could not be read back`() = runBlocking {
        val opened = opened()
        val today = opened.history().today

        opened.store.opens = false
        opened.log.weigh(today, 80.0)
        assertNull(opened.gym.logs?.log?.read())

        opened.store.opens = true
        opened.log.readAgain()
        assertEquals(listOf("80.0 kg"), opened.rows())
    }
}
