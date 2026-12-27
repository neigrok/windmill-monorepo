package works.windmill.app

import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.DeviceStart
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

// Over the library and a store of its own, as in the app.
class GymKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    // A store that opens or not, and ends a write as it is told, whether it wrote or not.
    private class Unsteady(private val store: GymStore) : GymStore {
        var opens = true
        var writes = true
        var end: GymEnd? = null

        override suspend fun read() = if (opens) store.read()?.let(::Moment) else null

        inner class Moment(private val moment: GymMoment) : GymMoment by moment {
            override suspend fun save(save: RoutineSave) = ended(if (writes) moment.save(save) else GymEnd.NotWritten)

            override suspend fun delete(routine: String) = ended(if (writes) moment.delete(routine) else GymEnd.NotWritten)
        }

        private fun ended(actual: GymEnd) = end ?: actual
    }

    private fun store(backedUp: File, leftOut: File) = Unsteady(
        StoredGym(
            PhoneDevice({ DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", "/usr/share/zoneinfo") }) {
                throw AssertionError("${it.call} failed")
            },
        ),
    )

    private suspend fun CoroutineScope.look(keeper: GymKeeper) {
        keeper.look()
        coroutineContext.job.children.forEach { it.join() }
    }

    private suspend fun CoroutineScope.keeper(store: GymStore) = GymKeeper(store, LibraryRules, this).also { look(it) }

    private val GymKeeper.program: Program get() = checkNotNull(gym).program

    private val squats = PlanLine("back-squat", List(3) { SetTarget(reps = 5, loadKg = 82.5) }, restSeconds = 90)

    @Test
    fun `a routine with a movement of one's own is there when the app is opened again`() = runBlocking {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val keeper = keeper(store(backedUp, leftOut))
        val routine = checkNotNull(keeper.newRoutineId())
        val row = Movement(checkNotNull(keeper.newMovementId()), "Big row", Equipment.Dumbbell, isPair = false)

        val open = PlanLine(row.id)
        val save = RoutineSave(null, routine, "Big day ", listOf(squats, open), listOf(MovementChange(null, row)))
        assertEquals(Kept.Made, keeper.save(save))

        val again = keeper(store(backedUp, leftOut))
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
    fun `what the library refuses is said as what is wrong with it`() = runBlocking {
        val keeper = keeper(store(phone.newFolder("backed_up"), phone.newFolder("left_out")))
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
        val store = store(phone.newFolder("backed_up"), phone.newFolder("left_out"))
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

    @Test
    fun `a gym that could not be read is opened when a person asks again, and stays when it cannot be read later`() = runBlocking {
        val store = store(phone.newFolder("backed_up"), phone.newFolder("left_out"))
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
}
