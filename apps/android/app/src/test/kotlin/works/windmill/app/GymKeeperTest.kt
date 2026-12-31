package works.windmill.app

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.RefusedWhy
import works.windmill.core.Remedy
import works.windmill.core.WhyNotTaken
import works.windmill.gym.RefusedChange
import works.windmill.gym.WhyRefused
import works.windmill.gym.nottaken.WhyNotTaken as ShownWhy
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.NameFault
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.WorkoutRules

// Over the library and a store of its own, as in the app.
class GymKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    private fun store() = UnsteadyGym(StoredGym(phoneDevice(phone.root)))

    private suspend fun CoroutineScope.look(keeper: GymKeeper) {
        keeper.look()
        coroutineContext.job.children.forEach { it.join() }
    }

    private suspend fun CoroutineScope.keeper(store: GymStore): GymKeeper {
        val coach = StoredGymCoach(phoneDevice(phone.root))
        val keeper = GymKeeper(store, coach, LibraryRules, NoWorkoutRules, ::libraryWeights, NothingOutside, { sharesNothing(this) }, this)
        look(keeper)

        return keeper
    }

    // No test here asks one.
    private object NoWorkoutRules : WorkoutRules {
        override val limits get() = throw AssertionError("asked for a limit")

        override fun now() = throw AssertionError("asked for the time")

        override fun loadSteps(loadKg: Double) = throw AssertionError("asked for the ladder")
    }

    private val GymKeeper.program: Program get() = checkNotNull(gym).program

    private val squats = PlanLine("back-squat", List(3) { SetTarget(reps = 5, loadKg = 82.5) }, restSeconds = 90)

    @Test
    fun `a routine with a movement of one's own is there when the app is opened again`() = runBlocking {
        val keeper = keeper(store())
        val routine = checkNotNull(keeper.newRoutineId())
        val row = Movement(checkNotNull(keeper.newMovementId()), "Big row", Equipment.Dumbbell, isPair = false)

        val open = PlanLine(row.id)
        val save = RoutineSave(null, routine, "Big day ", listOf(squats, open), listOf(MovementChange(null, row)))
        assertEquals(Kept.Made, keeper.save(save))

        val again = keeper(store())
        assertEquals(listOf(Routine(routine, "Big day", listOf(squats, open))), again.program.routines)
        assertEquals(row, again.program.movement(row.id))

        val kept = again.program.routines.single()
        val renamed = row.copy(name = "Bigger row")
        val edit = RoutineSave(kept, routine, "Bigger day", listOf(open), listOf(MovementChange(row, renamed)))
        assertEquals(Kept.Made, again.save(edit))
        assertEquals(listOf(Routine(routine, "Bigger day", listOf(open))), again.program.routines)
        assertEquals(listOf(renamed.copy(formerNames = listOf("Big row"))), again.program.search("BIG ROW"))

        val overOldRoutine = RoutineSave(kept, routine, "Small day", listOf(open), emptyList())
        assertEquals(Kept.Refused(Refusal.ChangedElsewhere), again.save(overOldRoutine))
        val newest = again.program.routines.single()
        val overOldMovement = RoutineSave(newest, routine, "Small day", listOf(open), listOf(MovementChange(row, row)))
        assertEquals(Kept.Refused(Refusal.ChangedElsewhere), again.save(overOldMovement))

        assertTrue(again.delete(routine))
        assertEquals(emptyList<Routine>(), again.program.routines)
        assertEquals(Kept.Refused(Refusal.Gone), again.save(edit))
    }

    @Test
    fun `a routine that came to the store from elsewhere is shown once it is read again`() = runBlocking {
        val store = store()
        val keeper = keeper(store)
        val elsewhere = keeper(store)
        val routine = checkNotNull(elsewhere.newRoutineId())
        assertEquals(Kept.Made, elsewhere.save(RoutineSave(null, routine, "Big day", listOf(squats), emptyList())))
        assertEquals(emptyList<Routine>(), keeper.program.routines)

        keeper.readAgain()

        assertEquals(listOf(Routine(routine, "Big day", listOf(squats))), keeper.program.routines)
    }

    @Test
    fun `a gym that was read before a write is not shown after it`() = runBlocking {
        val store = store()
        val isRead = CompletableDeferred<Unit>()
        val goesOn = CompletableDeferred<Unit>()
        var waits = false
        val slow = object : GymStore by store {
            override suspend fun read(): GymMoment? {
                val isSlow = waits
                waits = false
                val read = store.read()
                if (isSlow) {
                    isRead.complete(Unit)
                    goesOn.await()
                }
                return read
            }
        }
        val keeper = keeper(slow)
        val routine = checkNotNull(keeper.newRoutineId())

        waits = true
        val again = launch { keeper.readAgain() }
        isRead.await()
        val saved = async { keeper.save(RoutineSave(null, routine, "Big day", listOf(squats), emptyList())) }
        // One that does not wait for the reading has ended by then.
        withTimeoutOrNull(1_000) { saved.join() }
        goesOn.complete(Unit)

        assertEquals(Kept.Made, saved.await())
        again.join()
        assertEquals(listOf("Big day"), keeper.program.routines.map { it.name })
    }

    @Test
    fun `what the library refuses is said as what is wrong with it`() = runBlocking {
        val keeper = keeper(store())
        val routine = checkNotNull(keeper.newRoutineId())
        suspend fun refused(name: String, lines: List<PlanLine>) =
            (keeper.save(RoutineSave(null, routine, name, lines, emptyList())) as Kept.Refused).why

        val underZero = PlanLine("back-squat", listOf(SetTarget(reps = 5, loadKg = -10.0)))
        val refusals = listOf(
            refused(" ", listOf(squats)),
            refused("Big day", emptyList()),
            refused("Big day", List(51) { squats }),
            refused("Big day", listOf(squats.copy(sets = List(21) { SetTarget() }))),
            refused("Big day", listOf(underZero)),
        )
        val expected = listOf(
            Refusal.Name, Refusal.NoMovement, Refusal.TooManyMovements, Refusal.Targets, Refusal.LoadUnderZero,
        )
        assertEquals(expected, refusals)
        assertEquals(emptyList<Routine>(), keeper.program.routines)
    }

    @Test
    fun `a write whose end is not known is told by what stands afterwards`() = runBlocking {
        val store = store()
        val keeper = keeper(store)
        val save = RoutineSave(null, checkNotNull(keeper.newRoutineId()), " Big day", listOf(squats), emptyList())
        store.end = GymEnd.NotKnown

        store.writes = false
        assertEquals(Kept.NotWritten, keeper.save(save))
        store.writes = true
        assertEquals(Kept.Made, keeper.save(save))

        val kept = keeper.program.routines.single()
        val renamed = Movement("back-squat", "Big squat", Equipment.Barbell)
        val change = MovementChange(keeper.program.movement("back-squat"), renamed)
        store.writes = false
        assertEquals(Kept.NotWritten, keeper.save(RoutineSave(kept, kept.id, kept.name, kept.lines, listOf(change))))
        assertFalse(keeper.delete(kept.id))
        store.writes = true
        assertTrue(keeper.delete(kept.id))
    }

    // The newest is told, and closing it closes what its own moment told.
    private class RefusedGym(private val store: GymStore) : GymStore by store {
        val refusals = mutableListOf(RefusedChange("1", WhyRefused.Gone))

        override suspend fun readFirst() = read()

        override suspend fun read() = store.read()?.let { Moment(it, refusals.lastOrNull()) }

        inner class Moment(moment: GymMoment, override val refused: RefusedChange?) : GymMoment by moment {
            override suspend fun closeRefused(): GymEnd<Refusal> {
                refusals.remove(refused)

                return GymEnd.NotKnown
            }
        }
    }

    @Test
    fun `closing a line closes what was read there, and not what was refused meanwhile`() = runBlocking {
        val store = RefusedGym(store())
        val keeper = keeper(store)
        val told = checkNotNull(keeper.gym)

        store.refusals += RefusedChange("2", WhyRefused.ThereAlready)
        keeper.readAgain()
        assertTrue(told.closeRefused())

        assertEquals(listOf("2"), store.refusals.map { it.id })
        assertEquals("2", checkNotNull(keeper.gym).refused?.id)
    }

    @Test
    fun `a gym that could not be read is opened when a person asks again, and stays when it cannot be read later`() = runBlocking {
        val store = store()
        store.opens = false
        val keeper = keeper(store)
        assertTrue(keeper.isShut)
        assertNull(keeper.gym)
        assertNull(keeper.newRoutineId())

        store.opens = true
        look(keeper)
        assertFalse(keeper.isShut)
        assertEquals(64, keeper.program.movements.size)

        store.opens = false
        look(keeper)
        assertFalse(keeper.isShut)
    }

    @Test
    fun `a form asks the library's own rules`() {
        val limits = Limits(nameLength = 60, movements = 50, sets = 20, reps = 100, loadKg = 2000, loadDecimals = 2)
        assertEquals(limits, LibraryRules.limits)

        val long = "a".repeat(61)
        assertEquals(NameFault.TooLong, LibraryRules.nameFault(long, before = null))
        assertNull(LibraryRules.nameFault(long, before = long))
        assertEquals(NameFault.Missing, LibraryRules.nameFault(" ", before = "Big day"))

        assertFalse(LibraryRules.takesAssistance(Equipment.Dumbbell, isPair = true))
        assertTrue(LibraryRules.takesAssistance(Equipment.Dumbbell, isPair = false))
    }

    @Test
    fun `why the library says a change was refused is shown under the same name`() {
        val stored = RefusedWhy::class.java.declaredClasses.filter { RefusedWhy::class.java.isAssignableFrom(it) }
        val whys = stored.map { if (it == RefusedWhy.Full::class.java) RefusedWhy.Full(100u) else it.getField("INSTANCE").get(null) as RefusedWhy }

        assertEquals(15, whys.size)
        assertEquals(stored.map { it.simpleName }, whys.map { shownWhy(it).javaClass.simpleName })
        assertEquals(WhyRefused.Full(100), shownWhy(RefusedWhy.Full(100u)))
    }

    @Test
    fun `why the library says a workout was not taken, and the way out of it, are shown under the same names`() {
        val undated = WhyNotTaken.Undated(listOf("big set"))
        val tooMany = WhyNotTaken.TooManySets(5u)
        val stored = WhyNotTaken::class.java.declaredClasses.filter { WhyNotTaken::class.java.isAssignableFrom(it) }
        val other = WhyNotTaken.Other("big-code")
        val plain = stored.filter { it !in listOf(undated.javaClass, tooMany.javaClass, other.javaClass) }

        assertEquals(8, plain.size)
        assertEquals(plain.map { it.simpleName }, plain.map { shownWhy(it.getField("INSTANCE").get(null) as WhyNotTaken).javaClass.simpleName })
        assertEquals(ShownWhy.Undated(setOf("big set")), shownWhy(undated))
        assertEquals(ShownWhy.TooManySets(5), shownWhy(tooMany))
        assertEquals(ShownWhy.Other("big-code"), shownWhy(other))
        assertEquals(Remedy.entries.map { it.name.replace("_", "") }, Remedy.entries.map { shownRemedy(it).name.uppercase() })
    }
}
