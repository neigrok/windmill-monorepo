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

    @Test
    fun `a workout goes on with the next device over the same stores until it is finished`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = GymAnswer(GymEnd.Done, Turn(changed = listOf(Changed.GYM), reports = emptyList()))

        val (started, routine) = device(backedUp, leftOut).use { device ->
            val id = checkNotNull(device.mintRoutineId(device.program()).id)
            val sets = List(2) { PlanSet(reps = 5u, loadKg = 80.0) }
            val lines = listOf(PlanLine("back-squat", sets, restSeconds = 90u), PlanLine("pull-up", sets = null, restSeconds = null))
            val typed = TypedRoutine(id, isNew = true, "Big day", lines, movements = emptyList())
            assertEquals(written, device.saveRoutine(device.program(), typed))

            assertEquals(written, device.startWorkout(device.program(), id))
            repeat(2) { assertEquals(written, device.logSet(device.openWorkout(), "back-squat", loadKg = 82.5, reps = 5u)) }
            assertEquals(written, device.editWorkout(device.openWorkout(), WorkoutEdit.Add("bench-press")))

            val open = GymEnd.Refused(GymRefusal.WorkoutOpen(device.openWorkout().rack().workout))
            assertEquals(open, device.startWorkout(device.program(), routine = null).end)
            val nothing = GymEnd.Refused(GymRefusal.Reps)
            assertEquals(nothing, device.logSet(device.openWorkout(), "back-squat", loadKg = 82.5, reps = 0u).end)
            device.openWorkout().rack() to id
        }

        device(backedUp, leftOut).use { device ->
            val rack = device.openWorkout().rack()
            assertEquals(started, rack)
            assertEquals("Big day", rack.routineName)
            assertEquals("bench-press", rack.selected)
            assertEquals(listOf("back-squat" to 2, "pull-up" to 0, "bench-press" to 0), rack.movements.map { it.id to it.sets.size })
            assertEquals(listOf(false, true, false), rack.movements.map { it.takesAssistance })
            assertEquals(NextSet(loadKg = 82.5, reps = 5u), rack.movements.first().next)

            assertEquals(written, device.logSet(device.openWorkout(), "pull-up", loadKg = -20.0, reps = 8u))
            val shown = device.openWorkout()
            assertEquals(written, device.finishWorkout(shown))
            assertEquals(WorkoutState.NoneOpen, device.workout().state)
            val finished = GymEnd.Refused(GymRefusal.WorkoutFinished(rack.workout))
            assertEquals(finished, device.logSet(shown, "pull-up", loadKg = 0.0, reps = 8u).end)

            val held = (device.receipt(rack.workout).state as ReceiptState.Ended).receipt
            val receipt = held.receipt()
            assertEquals(listOf("back-squat" to 2, "pull-up" to 1, "bench-press" to 0), receipt.movements.map { it.id to it.sets.size })
            assertEquals(PlanOffer.SAVE, receipt.offer)
            assertEquals(written, device.keepPlan(held))
            val kept = device.program().routines().single { it.id == routine }
            assertEquals(listOf("back-squat", "pull-up", "bench-press"), kept.lines.map { it.movement })

            assertEquals(written, device.discardEndedWorkout(held))
            assertEquals(ReceiptState.NoneEnded, device.receipt(rack.workout).state)
        }
    }

    private fun Device.openWorkout(): HeldWorkout = (workout().state as WorkoutState.Open).workout

    @Test
    fun `a roadmap whose step was done is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = Turn(changed = listOf(Changed.ROADMAP), reports = emptyList())
        val nothing = RoadmapMade.Nothing

        val (id, small) = device(backedUp, leftOut).use { device ->
            val plan = readPlan("# Original roadmap\n\n- Big task\n- Last task\n")
            assertEquals(PlanCounts(steps = 3u, branches = 0u, done = 0u, notes = 0u), plan.counts())
            val list = device.roadmaps().list()
            val made = device.mintRoadmapId(list).made() as RoadmapMade.Roadmap
            assertEquals(made, device.createRoadmap(list, made.id, plan, name = "").made())

            val opened = device.board(made.id)
            val start = opened.steps(BoardColumnName.UP_NEXT).single()
            val step = device.mintStepId(opened).made() as RoadmapMade.Steps
            val typed = TypedStep(step.ids.single(), " Small task ", "Its words", RoadmapHue.SKY, follows = listOf(start.id))
            assertEquals(step, device.createStep(opened, typed).made())
            assertEquals(RoadmapAnswer(RoadmapEnd.Done(nothing), written), device.markStep(opened, start.id, StepMark.COMPLETE))
            val refused = RoadmapEnd.Refused(RoadmapRefusal.KeepsStart)
            assertEquals(refused, device.deleteSteps(opened, listOf(start.id)).end)
            made.id to step.ids.single()
        }

        device(backedUp, leftOut).use { device ->
            val counts = RoadmapCounts(done = 1u, total = 4u)
            val listed = device.roadmaps().list().listed("ORIGINAL").single()
            assertEquals(listOf(id, "Original roadmap", counts), listOf(listed.id, listed.title, listed.counts))

            val roadmap = device.board(id)
            assertEquals(RoadmapHead(id, "Original roadmap", counts, takesSteps = true), roadmap.head())
            assertEquals(listOf("Original roadmap"), roadmap.steps(BoardColumnName.DONE).map { it.name })
            assertEquals(setOf("Big task", "Last task", "Small task"), roadmap.steps(BoardColumnName.UP_NEXT).map { it.name }.toSet())

            val board = roadmap.board(everyStep.copy(words = "WORDS"))
            val found = BoardStep(
                small, "Small task", RoadmapHue.SKY, BoardColumnName.UP_NEXT, FoundLine("Its ", "words", ""),
                unlocks = null, opens = null, stepsToGo = null, completedAt = null, takesMark = true, isKept = false,
            )
            assertEquals(listOf(found), board.window(BoardColumnName.UP_NEXT, first = 0u, count = 10u))
            assertEquals(BoardPlace(BoardColumnName.UP_NEXT, 0u), board.place(small))
            assertEquals(ColumnShape(count = 0u, shown = 0u, isFolded = false), board.shape().done)
        }
    }

    private val everyStep = BoardQuery(
        BoardOrder.NEAREST, hues = emptyList(), words = "", branch = null, isDoneExpanded = false, revealed = null,
    )

    // Two rows at a time, as a screen takes them.
    private fun HeldRoadmap.steps(column: BoardColumnName): List<BoardStep> {
        val board = board(everyStep)
        val windows = generateSequence(0u) { first -> first + 2u }.map { first -> board.window(column, first, count = 2u) }
        return windows.takeWhile { it.isNotEmpty() }.flatten().toList()
    }

    private fun Device.board(id: String): HeldRoadmap = (openRoadmap(id).roadmap as AskedRoadmap.Open).roadmap

    private fun RoadmapsRead.list(): HeldRoadmaps = checkNotNull(roadmaps)

    private fun RoadmapAnswer.made(): RoadmapMade = (end as RoadmapEnd.Done).made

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
