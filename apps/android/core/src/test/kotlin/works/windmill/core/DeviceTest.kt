package works.windmill.core

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DeviceTest {
    @get:Rule
    val phone = TemporaryFolder()

    @Test
    fun `a device over new stores finds nothing to do`() {
        val turn = device(phone.newFolder("backed_up"), phone.newFolder("left_out")).use(Device::step)

        assertEquals(Turn(changed = emptyList(), reports = emptyList()), turn)
    }

    @Test
    fun `a store that does not open is told by a word of ours`() {
        val folder = phone.newFolder("no_folder").resolve("missing")

        val shut = device(folder, folder).use(Device::journal)

        val report = Report("journal.open", Cause.Failure("store.failed", CANNOT_OPEN))
        assertEquals(JournalRead(room = null, Turn(changed = emptyList(), reports = listOf(report))), shut)
    }

    @Test
    fun `a page that was saved is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = Turn(changed = listOf(Changed.JOURNAL), reports = emptyList())

        device(backedUp, leftOut).use { device ->
            val saved = device.savePage(device.room(), "2026-10-04", "Big task \uD83D\uDE00", typedOver = "")
            assertEquals(JournalAnswer(JournalEnd.DONE, written), saved)
        }

        device(backedUp, leftOut).use { device ->
            val page = HeldPage("2026-10-04", "Big task \uD83D\uDE00")
            val expected = HeldTonight(page, offersPlaceholder = false, isFirstOpen = false)
            assertEquals(expected, device.room().tonight("2026-10-04"))
            assertEquals(listOf(page), device.room().earlier("2026-10-05")?.window(first = 0u, count = 10u))
        }
    }

    @Test
    fun `a page too long is refused as that and nothing changes`() {
        device(phone.newFolder("backed_up"), phone.newFolder("left_out")).use { device ->
            val long = "a".repeat(maxPageBytes().toInt() + 1)
            val refused = device.savePage(device.room(), "2026-10-04", long, typedOver = "")

            val nothing = Turn(changed = emptyList(), reports = emptyList())
            assertEquals(JournalAnswer(JournalEnd.TOO_LONG, nothing), refused)
            assertEquals("", device.room().page("2026-10-04")?.words)
        }
    }

    @Test
    fun `a routine that was saved is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = Turn(changed = listOf(Changed.GYM), reports = emptyList())

        val (press, routine) = device(backedUp, leftOut).use { device ->
            val program = device.program()
            val press = checkNotNull(device.mintMovementId(program).id)
            val id = checkNotNull(device.mintRoutineId(program).id)
            val sets = listOf(PlanSet(reps = 5u, loadKg = 82.5), PlanSet(reps = null, loadKg = null))
            val lines = listOf(PlanLine(press, sets, restSeconds = 90u), PlanLine("back-squat", sets = null, restSeconds = null))

            val made = TypedMovement.New(press, "Big press", MovementPattern.PRESS, MovementLoading.ONE_DUMBBELL)
            val typed = TypedRoutine(id, isNew = true, "Big day", lines, movements = listOf(made))
            assertEquals(GymAnswer(GymEnd.Done, written), device.saveRoutine(program, typed))

            val taken = GymRefusal.Taken(GymRecord.Routine(id))
            val nothing = Turn(changed = emptyList(), reports = emptyList())
            assertEquals(GymAnswer(GymEnd.Refused(taken), nothing), device.saveRoutine(program, typed))
            press to HeldRoutine(id, "Big day", lines)
        }

        device(backedUp, leftOut).use { device ->
            val program = device.program()
            val expected = HeldMovement(press, "Big press", MovementPattern.PRESS, MovementLoading.ONE_DUMBBELL, formerNames = emptyList())
            assertEquals(listOf(routine), program.routines())
            assertEquals(listOf(expected), program.movements("big"))

            val typed = TypedRoutine(routine.id, isNew = false, "Bigger day", routine.lines, movements = emptyList())
            assertEquals(GymAnswer(GymEnd.Done, written), device.saveRoutine(program, typed))
            assertEquals(listOf(routine.copy(name = "Bigger day")), device.program().routines())
        }
    }

    private fun Device.program(): HeldProgram = checkNotNull(gym().program)

    private fun Device.room(): HeldJournal = checkNotNull(journal().room)

    private fun device(backedUp: File, leftOut: File): Device {
        return Device(DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", "/usr/share/zoneinfo"))
    }

    private companion object {
        // SQLITE_CANTOPEN.
        const val CANNOT_OPEN = 14
    }
}
