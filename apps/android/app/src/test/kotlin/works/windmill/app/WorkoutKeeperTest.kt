package works.windmill.app

import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.GymRecord
import works.windmill.core.GymRefusal
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Aim
import works.windmill.gym.workout.AimedLoad
import works.windmill.gym.workout.Comparison
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoadStep
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.PlanChange
import works.windmill.gym.workout.ReceiptLine
import works.windmill.gym.workout.Record
import works.windmill.gym.workout.RecordKind
import works.windmill.gym.workout.Saving
import works.windmill.gym.workout.SetAhead
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutLimits
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutStore

// Over the library and a store of its own, as in the app.
class WorkoutKeeperTest {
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
        val workouts get() = checkNotNull(gym.workouts)
        val work: WorkoutStore get() = workouts.work.store
        val open: Workout get() = checkNotNull(workouts.open)

        fun line(movement: String) = checkNotNull(open.movement(movement)).plan

        suspend fun addDay(vararg lines: PlanLine): String {
            val id = checkNotNull(keeper.newRoutineId())
            assertEquals(Kept.Made, keeper.save(RoutineSave(null, id, "Big day", lines.toList(), emptyList())))

            return id
        }

        // Answers its id.
        suspend fun start(routine: String?): String = (work.start(routine) as Outcome.Made).workout

        suspend fun log(movement: String, number: Int, loadKg: Double = 80.0) =
            work.log(open.id, NewSet(movement, number, Lift(loadKg, 5)), movesOn = false)
    }

    private suspend fun CoroutineScope.opened(): Opened {
        val opened = Opened(this)
        opened.keeper.look()
        coroutineContext.job.children.forEach { it.join() }

        return opened
    }

    private val squats = PlanLine("back-squat", List(2) { SetTarget(reps = 5, loadKg = 80.0) }, restSeconds = 90)
    private val rows = PlanLine("bench-press", listOf(SetTarget(reps = 8)))

    private fun refused(why: WorkoutRefusal) = Outcome.Refused(why)

    @Test
    fun `a workout is still there with its sets when the app is opened again, and ends with its receipt`() = runBlocking {
        val before = opened()
        val routine = before.addDay(squats, rows)
        val id = before.start(routine)
        assertEquals(LastTrained.Never, before.gym.program.lastTrained(routine))
        assertEquals(listOf(Outcome.Made(id), Outcome.Made(id)), listOf(before.log("back-squat", 1), before.log("back-squat", 2, 82.5)))
        val first = before.open.movements.first().logged.first()
        assertEquals(Outcome.Made(id), before.work.fix(id, first, Lift(77.5, 6), "Slow"))
        before.work.keepPlace(id, Place("bench-press", isHidden = true), dialled = null)

        // Another process knows of it before anybody has come to its gym.
        val unread = Opened(this)
        assertEquals(false, unread.keeper.isUnderWay)
        unread.keeper.readOnce()
        assertEquals(true, unread.keeper.isUnderWay)

        val after = opened()
        assertEquals(before.open, after.open)
        val (squat, press) = after.open.movements
        assertEquals(listOf(id, "Big day", Place("bench-press", isHidden = true)), after.open.run { listOf(this.id, this.routine, place) })
        val sets = listOf(
            LoggedSet(first.id, 1, Lift(77.5, 6), "Slow"),
            LoggedSet(squat.logged.last().id, 2, Lift(82.5, 5)),
        )
        assertEquals(sets, squat.logged)
        assertEquals(listOf(squats, 2, true, 90, false), squat.run { listOf(plan, plannedSets, isDone, restSeconds, mayChange) })
        assertEquals(listOf(SetAhead(3, aim = null)), squat.ahead)
        assertEquals(listOf(SetAhead(1, Aim(AimedLoad.FirstTime, 8))), press.ahead)
        assertEquals(listOf(rows, 1, false, true), press.run { listOf(plan, plannedSets, isDone, mayChange) })
        assertFalse(after.open.lastSetAt!!.isAfter(after.work.now()))

        assertEquals(Outcome.Made(id), after.log("back-squat", 3))
        assertEquals(Outcome.Made(id), after.work.remove(id, "bench-press"))
        assertNull(after.work.receipt(id))
        assertEquals(Outcome.Made(id), after.work.finish(id))
        assertNull(after.workouts.open)
        assertTrue(after.workouts.isRead)
        assertEquals(false, after.keeper.isUnderWay)
        after.keeper.isWorkoutInFront = true
        assertEquals(true, after.keeper.isUnderWay)
        assertEquals(LastTrained.DaysAgo(0), after.gym.program.lastTrained(routine))

        val receipt = checkNotNull(after.work.receipt(id))
        val lines = listOf(
            ReceiptLine("Back Squat", listOf(Lift(77.5, 6), Lift(82.5, 5), Lift(80.0, 5))),
            ReceiptLine("Bench Press", emptyList(), listOf(PlanChange.Removed)),
        )
        assertEquals(lines, receipt.lines)
        val facts = receipt.run { listOf(this.workout, this.routine, endedEarly, minutes, countOfSets, volumeKg, record, saving, isFirst) }
        assertEquals(listOf(id, "Big day", true, 1, 3, 1277.5, null, Saving.Offered, true), facts)
        assertEquals(Outcome.Made(id), after.work.saveToRoutine(id))
        assertEquals(listOf(listOf(squats)), after.gym.program.routines.map { it.lines })
        assertEquals(Saving.None, after.work.receipt(id)?.saving)

        // The next one of its routine aims at what was lifted in this one, and is told beside it.
        val kept = after.gym.program.routines.single()
        val freer = RoutineSave(kept, routine, "Big day", listOf(rows, squats.copy(sets = emptyList())), emptyList())
        assertEquals(Kept.Made, after.keeper.save(freer))
        val next = after.start(routine)
        assertEquals(Lift(80.0, 6), after.open.movement("back-squat")?.offer)
        val logs = (1..4).map { after.log("back-squat", it, 90.0) } + after.log("bench-press", 1)
        assertEquals(List(5) { Outcome.Made(next) }, logs)
        assertEquals(Outcome.Made(next), after.work.finish(next))
        val told = checkNotNull(after.work.receipt(next))
        assertFalse(told.isFirst)
        val lastTime = Comparison.LastTime(listOf(Lift(82.5, 5)))
        assertEquals(listOf(lastTime, Comparison.Planned(rows.sets)), told.lines.map { it.comparison })
        val today = LocalDate.now()
        assertEquals(Record(RecordKind.OneRepMax, "Back Squat", Lift(90.0, 5), 105.0, 96.3, today), told.record)
    }

    @Test
    fun `a set tapped twice at once is logged once`() = runBlocking {
        val opened = opened()
        opened.start(opened.addDay(squats))

        val taps = List(2) { async { opened.log("back-squat", 1) } }.awaitAll()

        assertEquals(listOf(Outcome.Made(opened.open.id), refused(WorkoutRefusal.SetChanged)), taps)
        assertEquals(1, opened.open.countOfSets)
        assertEquals(1, opened.store.mostAtOnce)
    }

    @Test
    fun `a new movement is kept with the swap that brings it in, or not at all`() = runBlocking {
        val opened = opened()
        val id = opened.start(opened.addDay(squats, rows))
        opened.log("back-squat", 1)
        val press = Movement(checkNotNull(opened.keeper.newMovementId()), "Big press", Equipment.Dumbbell, isPair = false)

        val logged = opened.work.swap(id, squats, squats, press, isNew = true)
        assertEquals(refused(WorkoutRefusal.MovementLogged), logged)
        assertNull(opened.gym.program.movement(press.id))

        val shorter = rows.copy(sets = listOf(SetTarget(reps = 3)))
        assertEquals(Outcome.Made(id), opened.work.swap(id, rows, shorter, press, isNew = true))
        assertEquals(press, opened.gym.program.movement(press.id))
        assertEquals(shorter.copy(movement = press.id), opened.line(press.id))

        val row = Movement(checkNotNull(opened.keeper.newMovementId()), "Big row", Equipment.Cable)
        assertEquals(Outcome.Made(id), opened.work.add(id, row, isNew = true))
        assertEquals(Outcome.Made(id), opened.work.move(id, row.id, 0))
        assertEquals(listOf(row.id, "back-squat", press.id), opened.open.movements.map { it.id })
        assertEquals(row, opened.gym.program.movement(row.id))
    }

    @Test
    fun `what cannot be done is told as the screens say it`() = runBlocking {
        val opened = opened()
        val work = opened.work
        val routine = opened.addDay(squats, rows)
        val id = opened.start(routine)
        opened.log("back-squat", 1)
        opened.log("back-squat", 2)
        val (set, deleted) = opened.open.movements.first().logged
        assertEquals(Outcome.Made(id), work.delete(id, deleted.id))
        val deadlift = checkNotNull(opened.gym.program.movement("deadlift"))
        val noName = MovementChange(deadlift, deadlift.copy(name = " "))
        val moved = MovementChange(deadlift.copy(name = "Old name"), deadlift)

        val refusals = listOf(
            work.start(routine),
            work.log(id, NewSet("back-squat", 2, Lift(80.0, 0)), movesOn = false),
            work.log(id, NewSet("back-squat", 2, Lift(5000.0, 5)), movesOn = false),
            work.log(id, NewSet("back-squat", 2, Lift(-5.0, 5)), movesOn = false),
            work.fix(id, set, set.lift, "a".repeat(5000)),
            work.fix(id, set.copy(note = "Other"), Lift(90.0, 5), ""),
            work.fix(id, deleted, Lift(90.0, 5), ""),
            work.change(id, rows, rows.copy(sets = List(21) { SetTarget(5) })),
            work.change(id, rows.copy(restSeconds = 60), rows.copy(sets = emptyList())),
            work.remove(id, "back-squat"),
            work.remove(id, "deadlift"),
            work.add(id, checkNotNull(opened.gym.program.movement("back-squat")), isNew = false),
            work.add(id, deadlift.copy(id = checkNotNull(opened.keeper.newMovementId()), name = " "), isNew = true),
            work.keepMovement(id, noName),
            work.keepMovement(id, moved),
            work.keepMovement("other-workout", noName),
        )
        val expected = listOf(
            WorkoutRefusal.AlreadyOpen, WorkoutRefusal.Lift, WorkoutRefusal.Lift, WorkoutRefusal.LoadUnderZero,
            WorkoutRefusal.Note, WorkoutRefusal.SetChanged, WorkoutRefusal.SetGone, WorkoutRefusal.Targets,
            WorkoutRefusal.PlanChanged, WorkoutRefusal.MovementLogged,
            WorkoutRefusal.PlanChanged, WorkoutRefusal.PlanChanged, WorkoutRefusal.MovementName,
            WorkoutRefusal.MovementName, WorkoutRefusal.PlanChanged, WorkoutRefusal.NoLongerOpen,
        )
        assertEquals(expected.map(::refused), refusals)

        // A routine that is changed or gone since keeps no plan of the workout.
        assertEquals(Outcome.Made(id), work.remove(id, "bench-press"))
        assertEquals(Outcome.Made(id), work.finish(id))
        val kept = opened.gym.program.routines.single()
        val changed = RoutineSave(kept, routine, "Big day", listOf(squats.copy(restSeconds = 60)), emptyList())
        assertEquals(Kept.Made, opened.keeper.save(changed))
        assertEquals(Saving.RoutineChanged, work.receipt(id)?.saving)
        assertEquals(refused(WorkoutRefusal.RoutineChanged), work.saveToRoutine(id))
        assertTrue(opened.keeper.delete(routine))
        assertEquals(refused(WorkoutRefusal.RoutineGone), work.saveToRoutine(id))
        assertEquals(refused(WorkoutRefusal.RoutineGone), work.start(routine))

        val over = listOf(work.log(id, NewSet("back-squat", 2, set.lift), movesOn = false), work.delete(id, set.id), work.finish("no-workout"))
        assertEquals(List(3) { refused(WorkoutRefusal.NoLongerOpen) }, over)
        assertEquals(List(2) { Outcome.Made(id) }, List(2) { work.discard(id) })
        assertNull(work.receipt(id))
    }

    @Test
    fun `every refusal of the library has its word`() {
        val expected = mapOf(
            WorkoutRefusal.Lift to listOf(GymRefusal.Reps, GymRefusal.SetLoadBound),
            WorkoutRefusal.LoadUnderZero to listOf(GymRefusal.SetLoadFloor, GymRefusal.LoadFloor(0u, 0u)),
            WorkoutRefusal.Note to listOf(GymRefusal.NoteTooLong),
            WorkoutRefusal.SetChanged to listOf(GymRefusal.OtherSet("a"), GymRefusal.Stale(GymRecord.Set("a"))),
            WorkoutRefusal.SetGone to listOf(GymRefusal.Gone(GymRecord.Set("a"))),
            WorkoutRefusal.MovementLogged to listOf(GymRefusal.MovementLogged("a")),
            WorkoutRefusal.PlanChanged to listOf(
                GymRefusal.MovementAbsent("a"), GymRefusal.MovementRepeated, GymRefusal.Stale(GymRecord.Workout("a")),
            ),
            WorkoutRefusal.Targets to listOf(GymRefusal.SetCount(0u), GymRefusal.LoadBound(0u, 0u)),
            WorkoutRefusal.TooManyMovements to listOf(GymRefusal.LineCount),
            WorkoutRefusal.MovementName to listOf(GymRefusal.NameBlank, GymRefusal.NameTooLong),
            WorkoutRefusal.AlreadyOpen to listOf(GymRefusal.WorkoutOpen("a")),
            WorkoutRefusal.NoLongerOpen to listOf(GymRefusal.WorkoutFinished("a"), GymRefusal.Gone(GymRecord.Workout("a"))),
            WorkoutRefusal.RoutineGone to listOf(GymRefusal.Gone(GymRecord.Routine("a"))),
            WorkoutRefusal.RoutineChanged to listOf(GymRefusal.Stale(GymRecord.Routine("a"))),
            WorkoutRefusal.Other to listOf(
                GymRefusal.WorkoutUndated, GymRefusal.MovementUnknown("a"), GymRefusal.SetsSpent, GymRefusal.PlanAbsent,
                GymRefusal.OtherRoutines, GymRefusal.Taken(GymRecord.Set("a")), GymRefusal.Gone(GymRecord.Movement("a")),
                GymRefusal.Stale(GymRecord.Movement("a")),
            ),
        )

        assertEquals(WorkoutRefusal.entries.toSet(), expected.keys)
        assertEquals(expected, expected.mapValues { (why, refusals) -> refusals.filter { workoutRefusal(it) == why } })
    }

    @Test
    fun `a write whose end is not known is told by what stands afterwards`() = runBlocking {
        val opened = opened()
        val work = opened.work
        val routine = opened.addDay(squats, rows)
        val deadlift = checkNotNull(opened.gym.program.movement("deadlift"))
        val pullUp = checkNotNull(opened.gym.program.movement("pull-up"))
        val renamed = MovementChange(deadlift, deadlift.copy(name = "Big deadlift"))
        val place = Place("deadlift", isHidden = true)
        val longer = rows.copy(sets = rows.sets + rows.sets)
        opened.store.end = GymEnd.NotKnown

        // Each is asked for in vain first, and then once more.
        suspend fun told(ask: suspend (Opened) -> Outcome): Boolean {
            opened.store.writes = false
            val inVain = ask(opened)
            opened.store.writes = true
            val made = ask(opened)

            return inVain == Outcome.NotWritten && made is Outcome.Made
        }

        val started = told { it.work.start(routine) }
        val id = opened.open.id
        val within = listOf<suspend (Opened) -> Outcome>(
            { it.log("back-squat", 1) },
            { now -> work.fix(id, now.open.movements.first().logged.single(), Lift(90.0, 3), "Slow") },
            { now -> work.delete(id, now.open.movements.first().logged.single().id) },
            { work.change(id, rows, longer) },
            { work.swap(id, longer, longer, deadlift, isNew = false) },
            { work.add(id, pullUp, isNew = false) },
            { work.move(id, "pull-up", 0) },
            { work.keepMovement(id, renamed) },
            { work.remove(id, "back-squat") },
        )
        val told = within.map { told(it) }
        assertEquals(listOf(true) + List(9) { true }, listOf(started) + told)

        work.keepPlace(id, place, dialled = null)
        assertEquals(place, opened.open.place)
        val ended = listOf(told { it.work.finish(id) }, told { it.work.saveToRoutine(id) }, told { it.work.discard(id) })
        assertEquals(List(3) { true }, ended)
        assertEquals(listOf("deadlift", "pull-up"), opened.gym.program.routines.single().lines.map { it.movement })

        val open = opened.start(null)
        assertTrue(told { it.work.discard(open) })
        assertNull(opened.workouts.open)
    }

    @Test
    fun `a workout that cannot be read after a write is shown neither open nor over until it is read again`() = runBlocking {
        val opened = opened()
        val routine = opened.addDay(squats)
        opened.store.opens = false

        assertEquals(Outcome.NotWritten, opened.work.start(routine))
        assertFalse(opened.workouts.isRead)
        assertNull(opened.workouts.open)
        assertEquals(1, opened.gym.program.routines.size)

        // A second try is told of the one that it made, and shows it.
        opened.store.opens = true
        assertEquals(refused(WorkoutRefusal.AlreadyOpen), opened.work.start(routine))
        assertTrue(opened.workouts.isRead)
        val id = opened.open.id

        opened.store.opens = false
        assertEquals(Outcome.Made(id), opened.log("back-squat", 1))
        assertFalse(opened.workouts.isRead)
        opened.store.opens = true
        opened.work.readAgain()
        assertEquals(1, opened.open.countOfSets)
    }

    @Test
    fun `the rack asks the library's own rules`() = runBlocking {
        val rules = opened().work

        assertEquals(WorkoutLimits(reps = 500, noteBytes = 4000), rules.limits)
        assertEquals(listOf(LoadStep(-10.0, 90.0), LoadStep(-2.5, 97.5), LoadStep(2.5, 102.5), LoadStep(10.0, 110.0)), rules.loadSteps(100.0))
    }
}
