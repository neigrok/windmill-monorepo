package works.windmill.core

import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DeviceTest {
    @get:Rule
    val phone = TemporaryFolder()

    @Test
    fun `a device over new stores has nothing to send and waits for nothing`() {
        val turns = device(phone.newFolder("backed_up"), phone.newFolder("left_out")).use { device ->
            LaneName.entries.map(device::step)
        }

        val resting = LaneName.entries.map { lane ->
            Turn(changed = emptyList(), more = emptyList(), orders = listOf(Order.Rest(lane)), reports = emptyList())
        }
        assertEquals(resting, turns)
    }

    @Test
    fun `a store that does not open is told by a word of ours`() {
        val backedUp = phone.newFolder("backed_up")
        backedUp.resolve("stores/journal/journal.db").mkdirs()

        val shut = device(backedUp, phone.newFolder("left_out")).use(Device::journal)

        val report = Report("journal.open", Cause.Failure("store.failed", CANNOT_OPEN))
        val told = Turn(changed = emptyList(), more = emptyList(), orders = emptyList(), reports = listOf(report))
        assertEquals(JournalRead(room = null, offersKeep = false, showsInk = false, told), shut)
    }

    @Test
    fun `a page that was saved is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = written(LaneName.JOURNAL)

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

            val nothing = Turn(changed = emptyList(), more = emptyList(), orders = emptyList(), reports = emptyList())
            assertEquals(JournalAnswer(JournalEnd.TOO_LONG, nothing), refused)
            assertEquals("", device.room().page("2026-10-04")?.words)
        }
    }

    @Test
    fun `a routine that was saved is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = written(LaneName.GYM)

        val (press, routine) = device(backedUp, leftOut).use { device ->
            val program = device.program()
            val press = checkNotNull(device.mintMovementId(program).id)
            val id = checkNotNull(device.mintRoutineId(program).id)
            val sets = listOf(PlanSet(reps = 5u, loadKg = 82.5), PlanSet(reps = null, loadKg = null))
            val lines = listOf(PlanLine(press, sets, restSeconds = 90u), PlanLine("back-squat", sets = null, restSeconds = null))

            val made = TypedMovement.New(MadeMovement(press, "Big press", MovementPattern.PRESS, MovementLoading.ONE_DUMBBELL))
            val typed = TypedRoutine(id, isNew = true, "Big day", lines, movements = listOf(made))
            assertEquals(GymAnswer(GymEnd.Done, written), device.saveRoutine(program, typed))

            val taken = GymRefusal.Taken(GymRecord.Routine(id))
            val nothing = Turn(changed = emptyList(), more = emptyList(), orders = emptyList(), reports = emptyList())
            assertEquals(GymAnswer(GymEnd.Refused(taken), nothing), device.saveRoutine(program, typed))
            press to HeldRoutine(id, "Big day", lines)
        }

        device(backedUp, leftOut).use { device ->
            val program = device.program()
            val expected = HeldMovement(press, "Big press", MovementPattern.PRESS, MovementLoading.ONE_DUMBBELL, formerNames = emptyList())
            assertEquals(listOf(ListedRoutine(routine, LastTrained.Never)), program.routines())
            assertEquals(listOf(expected), program.movements("big"))

            val typed = TypedRoutine(routine.id, isNew = false, "Bigger day", routine.lines, movements = emptyList())
            assertEquals(GymAnswer(GymEnd.Done, written), device.saveRoutine(program, typed))
            val renamed = routine.copy(name = "Bigger day")
            assertEquals(listOf(ListedRoutine(renamed, LastTrained.Never)), device.program().routines())
        }
    }

    @Test
    fun `a workout goes on with the next device over the same stores until it is finished`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = GymAnswer(GymEnd.Done, written(LaneName.GYM))

        val (started, routine) = device(backedUp, leftOut).use { device ->
            val id = checkNotNull(device.mintRoutineId(device.program()).id)
            val sets = List(2) { PlanSet(reps = 5u, loadKg = 80.0) }
            val lines = listOf(PlanLine("back-squat", sets, restSeconds = 90u), PlanLine("pull-up", sets = null, restSeconds = null))
            val typed = TypedRoutine(id, isNew = true, "Big day", lines, movements = emptyList())
            assertEquals(written, device.saveRoutine(device.program(), typed))

            assertEquals(written, device.startWorkout(device.program(), id))
            val workout = device.rack().workout
            fun logged(number: UInt, reps: UInt = 5u) =
                device.logSet(device.program(), workout, RackSet("back-squat", number, loadKg = 82.5, reps), movesOn = false)
            assertEquals(listOf(written, written), listOf(logged(number = 1u), logged(number = 2u)))
            assertEquals(GymEnd.Refused(GymRefusal.OtherSet("back-squat")), logged(number = 2u).end)
            assertEquals(GymEnd.Refused(GymRefusal.Reps), logged(number = 3u, reps = 0u).end)

            val press = checkNotNull(device.mintMovementId(device.program()).id)
            val made = MadeMovement(press, "Big press", MovementPattern.PRESS, MovementLoading.PAIR_OF_DUMBBELLS)
            assertEquals(written, device.editWorkout(device.program(), workout, WorkoutEdit.Add(press), made))
            val hidden = WorkoutEdit.StandAt("pull-up", isHidden = true, RackSet("pull-up", 1u, loadKg = -20.0, reps = 6u))
            assertEquals(written, device.editWorkout(device.program(), workout, hidden, made = null))

            val open = GymEnd.Refused(GymRefusal.WorkoutOpen(workout))
            assertEquals(open, device.startWorkout(device.program(), routine = null).end)
            device.rack() to id
        }

        device(backedUp, leftOut).use { device ->
            val rack = device.rack()
            val workout = rack.workout
            assertEquals(started, rack)
            assertEquals(listOf("Big day", "pull-up", true), listOf(rack.routineName, rack.selected, rack.isHidden))
            val walked = rack.movements.map { listOf(it.movement?.name, it.sets.size, it.plannedSets, it.isDone, it.mayChange) }
            val expected = listOf(
                listOf("Back Squat", 2, 2u, true, false),
                listOf("Pull Up", 0, null, false, true),
                listOf("Big press", 0, null, false, true),
            )
            assertEquals(expected, walked)
            assertEquals(listOf(SetAhead(3u, aim = null)), rack.movements.first().ahead)
            assertEquals(
                listOf(NextSet(loadKg = 82.5, reps = 5u), NextSet(loadKg = -20.0, reps = 6u)),
                rack.movements.take(2).map { it.next },
            )

            val shown = device.program()
            assertEquals(written, device.logSet(shown, workout, RackSet("pull-up", 1u, loadKg = -20.0, reps = 8u), movesOn = true))
            assertEquals(written, device.finishWorkout(device.program(), workout))
            assertEquals(WorkoutState.NoneOpen, device.program().workout())
            val late = device.logSet(shown, workout, RackSet("pull-up", 2u, loadKg = 0.0, reps = 8u), movesOn = true)
            assertEquals(GymEnd.Refused(GymRefusal.WorkoutFinished(workout)), late.end)

            val receipt = (device.receipt(workout).state as ReceiptState.Ended).receipt
            val told = receipt.movements.map { Triple(it.movement?.name, it.sets.size, it.revisions) }
            val added = listOf(LineRevision.Added)
            assertEquals(
                listOf(Triple("Back Squat", 2, emptyList()), Triple("Pull Up", 1, emptyList()), Triple("Big press", 0, added)),
                told,
            )
            assertEquals(listOf(PlanOffer.SAVE, 1u, true), listOf(receipt.offer, receipt.minutes, receipt.isFirst))
            assertEquals(written, device.keepPlan(device.program(), workout))
            val (kept, lastTrained) = device.program().routines().single { it.routine.id == routine }
            assertEquals(rack.movements.map { it.id }, kept.lines.map { it.movement })
            assertEquals(LastTrained.At(rack.startedAtMs), lastTrained)

            val program = device.program()
            val lastSets = listOf(
                LastSet("back-squat", loadKg = 82.5, reps = 5u, rack.startedAtMs),
                LastSet("pull-up", loadKg = -20.0, reps = 8u, rack.startedAtMs),
            )
            assertEquals(lastSets, program.lastSets().sortedBy { it.movement })
            assertEquals(listOf(Training(workout, rack.startedAtMs, setCount = 3u, movementCount = 2u)), program.trainings(routine))

            assertEquals(written, device.discardWorkout(device.program(), workout))
            assertEquals(ReceiptState.NoneEnded, device.receipt(workout).state)
        }
    }

    private fun Device.rack(): Rack = (program().workout() as WorkoutState.Open).rack

    @Test
    fun `a roadmap whose step was done is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = written(LaneName.ROADMAP)
        val nothing = RoadmapMade.Nothing

        val (id, small) = device(backedUp, leftOut).use { device ->
            val plan = readPlan("# Original roadmap\n\n- Big task\n- Last task\n")
            assertEquals(PlanCounts(steps = 3u, branches = 0u, done = 0u, notes = 0u), plan.counts())
            val list = device.roadmaps().list()
            val made = device.mintRoadmapId(list).made() as RoadmapMade.Roadmap
            assertEquals(made, device.createRoadmap(list, made.id, plan, name = "", folder = null).made())

            val opened = device.board(made.id)
            val start = opened.steps(BoardColumnName.UP_NEXT).single()
            val begun = checkNotNull(device.beginStep(opened, name = "Small task", after = start.id).step)
            assertEquals(listOf("Small task", listOf(start.id)), listOf(begun.name, begun.step.requires))
            val step = RoadmapMade.Steps(listOf(begun.step.id))
            val placed = NewStep(begun.step.id, RoadmapHue.SKY, requires = listOf(start.id), opens = listOf(), roadmap = null, links = listOf())
            assertEquals(step, device.createStep(opened, TypedStep(placed, " Small task ", "Its words", line = "")).made())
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
            assertEquals(RoadmapHead(id, "Original roadmap", counts, takesSteps = true, isSubtree = false), roadmap.head())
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
    @Test
    fun `what is typed for Coach and a note are there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = GymAnswer(GymEnd.Done, written(LaneName.GYM))
        val picture = "picture-of-the-big-task"
        val original = byteArrayOf(1, 2, 3)

        val note = device(backedUp, leftOut).use { device ->
            assertEquals(true, checkNotNull(device.gymSetup().setup).isOffered())
            val field = checkNotNull(device.gymQuestion(thread = null).question)
            val chosen = QuestionPicture.Chosen(picture, "image/png", original, model = byteArrayOf(4))
            assertEquals(written, device.keepGymQuestion(field, "Big task?", chosen))

            val notes = checkNotNull(device.notes().notes)
            val id = checkNotNull(device.mintNoteId(notes).id)
            assertEquals(written, device.saveNote(notes, TypedNote(id, isNew = true, "Big goal\nSmall steps")))
            HeldNote(id, "Big goal", "Small steps", "Big goal\nSmall steps")
        }

        device(backedUp, leftOut).use { device ->
            assertEquals(false, checkNotNull(device.gymSetup().setup).isOffered())
            val field = checkNotNull(device.gymQuestion(thread = null).question)
            assertEquals("Big task?", field.text())
            assertEquals(picture, field.picture()?.id)
            assertArrayEquals(original, field.picture()?.bytes)
            assertArrayEquals(original, (device.gymSentPicture(picture).picture as SentPicture.Here).bytes)
            assertEquals(listOf(note), checkNotNull(device.notes().notes).all())

            val conversations = checkNotNull(device.gymConversations().conversations)
            assertEquals(listOf(0u, emptyList<GymConversationRow>()), conversations.run { listOf(count(), window(0u, 5u)) })
            val gone = checkNotNull(device.gymConversation("gone-talk").conversation)
            assertEquals(listOf(null, 0u, emptyList<GymMessage>()), gone.run { listOf(title(), count(), window(0u, 5u)) })

            val name = GymProposalName.Routine("gone-proposal")
            val decided = device.decideGymProposal(checkNotNull(device.gymProposals().proposals), name, GymVerdict.APPLY)
            assertEquals(GymEnd.Refused(GymRefusal.Gone(GymRecord.Proposal("gone-proposal"))), decided.end)
        }
    }

    @Test
    fun `what is typed for Coach about a roadmap is there for the next device over the same stores`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val written = RoadmapAnswer(RoadmapEnd.Done(RoadmapMade.Nothing), written(LaneName.ROADMAP))
        val picture = "picture-of-the-big-task"
        val original = byteArrayOf(1, 2, 3)

        val roadmap = device(backedUp, leftOut).use { device ->
            val list = device.roadmaps().list()
            val id = (device.mintRoadmapId(list).made() as RoadmapMade.Roadmap).id
            device.createRoadmap(list, id, readPlan("# Original roadmap\n\n- Big task\n"), name = "", folder = null)

            val field = checkNotNull(device.roadmapQuestion(id, step = null).question)
            val chosen = QuestionPicture.Chosen(picture, "image/png", original, model = byteArrayOf(4))
            assertEquals(written, device.keepRoadmapQuestion(field, "Next task?", chosen))
            id
        }

        device(backedUp, leftOut).use { device ->
            val field = checkNotNull(device.roadmapQuestion(roadmap, step = null).question)
            assertEquals("Next task?", field.text())
            assertEquals(picture, field.picture()?.id)
            assertArrayEquals(original, field.picture()?.bytes)
            assertArrayEquals(original, (device.roadmapSentPicture(picture).picture as SentPicture.Here).bytes)
            assertEquals("", checkNotNull(device.roadmapQuestion(null, step = null).question).text())

            val conversations = checkNotNull(device.roadmapConversations(current = roadmap, only = null).conversations)
            assertEquals(listOf(0u, emptyList<RoadmapConversationRow>()), conversations.run { listOf(count(), window(0u, 5u)) })
            val gone = checkNotNull(device.roadmapConversation("gone-talk").conversation)
            assertEquals(listOf(null, null, 0u), gone.run { listOf(title(), subject(), count()) })

            assertEquals(OpenedRoadmapProposal.Gone, device.openRoadmapProposal(gone, "gone-proposal").opened)
            val rejected = device.rejectRoadmapProposal(gone, "gone-proposal")
            assertEquals(RoadmapProposalEnd.Refused(RoadmapProposalRefusal.GONE), rejected.end)
        }
    }

    // The second device has the files that Android copies and nothing of what it leaves out, and the same key signs there.
    @Test
    fun `a key that the service keeps is made once and opens the account on a phone set up from this one`() {
        val backedUp = phone.newFolder("backed_up")
        val leftOut = phone.newFolder("left_out")
        val nothing = Turn(changed = emptyList(), more = emptyList(), orders = emptyList(), reports = emptyList())
        val john = listOf("John Doe")

        device(backedUp, leftOut).use { device ->
            val greets = device.beginSignIn("John Doe", "John", "john@example.com", john).progress as AccountProgress.Greets
            val unheard = greets.hellos.map { hello -> HelloAnswer(hello.lane, null) }
            assertEquals(AccountProgress.Rests, device.hearFirstHellos("John Doe", unheard, john).progress)

            val making = (device.keyTask(john).task as KeyTask.Makes).making
            assertNull(making.call("cleared"))
            val call = checkNotNull(making.call("""{"id":"first-key","response":{}}"""))
            assertEquals(listOf(CallMethod.PUT, "/v1/me/restore-key"), listOf(call.method(), call.path()))
            assertEquals("""{"answer":{"id":"first-key","response":{}}}""", call.body())

            assertEquals(KeyKeptTurn(nothing, ApiFailure.TRANSPORT), device.hearKeyKept(making, status = null))
            assertEquals(KeyKeptTurn(nothing, failure = null), device.hearKeyKept(making, status = 204u))
            assertEquals(KeyTaskTurn(task = null, nothing), device.keyTask(john))
        }

        device(backedUp, phone.newFolder("left_out_anew")).use { device ->
            assertEquals(AccountProgress.Rests, device.resumeAccount(credentials = emptyList()).progress)
            val door = (device.keyTask(credentials = emptyList()).task as KeyTask.Opens).door
            val signed = """{"id":"first-key","response":{"userHandle":"Sm9obiBEb2U"}}"""
            door.hearKey(signed)
            assertEquals("/v1/auth/restore/challenge", (door.next() as RestoreNext.Calls).call.path())
            assertNull(door.hearCall(201u, """{"challenge":"first-words"}""".encodeToByteArray()))
            assertEquals(true, (door.next() as RestoreNext.Signs).request.contains("first-words"))

            door.hearKey(signed)
            assertEquals("""{"answer":$signed}""", (door.next() as RestoreNext.Calls).call.body())
            val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token"}"""
            assertNull(door.hearCall(200u, opened.encodeToByteArray()))
            assertEquals(RestoreNext.Over, door.next())

            val session = (device.endRestore(door, credentials = emptyList()).restored as Restored.SignsIn).session
            assertEquals(listOf("John Doe", "first-token"), listOf(session.account(), session.credential()))
        }
    }

    private fun HeldRoadmap.steps(column: BoardColumnName): List<BoardStep> {
        val board = board(everyStep)
        val windows = generateSequence(0u) { first -> first + 2u }.map { first -> board.window(column, first, count = 2u) }
        return windows.takeWhile { it.isNotEmpty() }.flatten().toList()
    }

    // A store that was written is read again, and has something to send.
    private fun written(lane: LaneName) =
        Turn(changed = listOf(lane), more = listOf(lane), orders = emptyList(), reports = emptyList())

    private fun Device.board(id: String): HeldRoadmap = (openRoadmap(id).roadmap as AskedRoadmap.Open).roadmap

    private fun RoadmapsRead.list(): HeldRoadmaps = checkNotNull(roadmaps)

    private fun RoadmapAnswer.made(): RoadmapMade = (end as RoadmapEnd.Done).made

    private fun Device.program(): HeldGym = checkNotNull(gym().gym)

    private fun Device.room(): HeldJournal = checkNotNull(journal().room)

    private fun device(backedUp: File, leftOut: File): Device {
        return Device(DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo"))
    }

    private companion object {
        // SQLITE_CANTOPEN.
        const val CANNOT_OPEN = 14
    }
}
