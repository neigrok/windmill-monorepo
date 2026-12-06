package works.windmill.gym.domain.coach

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import works.windmill.domain.kit.*
import works.windmill.domain.testing.RegistryCheck
import works.windmill.domain.testing.withActionContext
import works.windmill.gym.domain.sync.Exercise
import works.windmill.gym.domain.sync.GymRefusal
import works.windmill.gym.domain.sync.Session
import works.windmill.gym.domain.sync.TrainingSet
import works.windmill.sync.api.Change
import works.windmill.sync.api.CommitOutcome
import works.windmill.sync.api.Gesture
import works.windmill.sync.api.NewID
import works.windmill.sync.api.RecordRef
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.Json
import works.windmill.sync.core.MeasureUnit
import works.windmill.sync.core.RecordID
import works.windmill.sync.core.RefusalCode
import works.windmill.sync.modelserver.GymServerRules
import works.windmill.sync.schema.Gym
import works.windmill.sync.schema.SyncSchema
import works.windmill.sync.testing.SteppedEngine

// A Coach conversation on the real engine, over a model server shared by every phone, and the pure reads over its messages. The shared vectors hold OpenTurn, the round, EndTurn and every other clear of the mark, a call's record and a read's week.
class ConversationTests {
    private class Phone(val engine: SteppedEngine, context: ActionContext) {
        val runner = ActionRunner(engine.replica, SyncSchema.registry, FixedZone(0), context)
        fun thread(id: Id<CoachThread>): CoachThread? = runner.read(CoachThread.scope) { it.repository(CoachThread).find(id, ViewMode.stored) }
        fun threads(): List<CoachThread> = runner.read(CoachThread.scope) { it.repository(CoachThread).all(ViewMode.stored) }
        fun messages(): List<CoachMessage> = runner.read(CoachMessage.scope) { it.repository(CoachMessage).all(ViewMode.stored) }
        fun message(id: Id<CoachMessage>): CoachMessage = messages().single { it.id == id }
        fun device(key: String): Json? = runner.read(CoachMessage.scope) { it.device(key) }
        fun open(question: String = "How heavy today?", thread: Id<CoachThread>? = null, pictures: List<Picture> = emptyList()): OpenTurn.Turn =
            (runner.run(OpenTurn(thread, question, pictures)) as Outcome.Committed).result
    }

    private fun twoPhones(body: (Phone, Phone) -> Unit) = runBlocking<Unit> {
        SteppedEngine(SyncSchema.registry, 1_800_000_000_000L, rules = GymServerRules()).use { engine ->
            withActionContext { context ->
                val second = engine.device()
                body(Phone(engine, context), Phone(second, context))
            }
        }
    }

    // What the executor does for a call's record, without a call to run.
    private class RecordCall(val message: Id<CoachMessage>, val call: AbilityCall) : Action<RecordCall.Loaded, AbilityCall?, GymRefusal> {
        data class Loaded(val message: CoachMessage, val moment: Moment)
        override val scope = CoachMessage.scope
        override val refusals = GymRefusal
        override fun load(read: Reader) = Loaded(read.repository(CoachMessage).find(message, ViewMode.drawn)!!, read.moment)
        override fun decide(loaded: Loaded, ids: IDSource): Decision<AbilityCall?, GymRefusal> {
            val recorded = loaded.message.recorded(call) ?: return Decision.Unchanged(null)
            val plan = Plan()
            plan.update(Valid(loaded.message.copy(calls = loaded.message.calls + recorded), CoachMessage, listOf("calls"), loaded.moment), listOf("calls"))
            return Decision.Write(plan, recorded)
        }
    }

    private fun picture(n: Int, localOnly: Boolean = true) = Picture("picture0000000$n", "image/jpeg", localOnly)
    private fun row(picture: Picture) = CoachPictureRow(picture.id, picture.mediaType, 1200, 900, 345_678)
    private fun gone(type: String, id: Id<*>) = GymRefusal.Gone(RecordRef(type, id.record), Refused.Path.predicted)

    // The round rides the real engine's device rows: it recovers while it names the running turn, a stale one clears, and the end takes both rows in one write.
    @Test fun aRoundRecoversWhileItNamesTheTurnAndTheEndClearsBothRows() = twoPhones { a, _ ->
        val first = a.open("First")
        val callId = "callAAAAAAAAAAAAAAAAAA"
        assertTrue(a.runner.run(BeginRound(first.coach, callId, 12)) is Outcome.Committed)
        assertEquals(Outcome.Unchanged(Mark(first.coach.record.string, callId, 12, roundRow = true)), a.runner.run(RecoverMark()))
        val second = a.open("Second", first.thread)
        val stale = a.runner.run(RecoverMark()) as Outcome.Committed
        assertEquals(Mark(second.coach.record.string, null, 0, roundRow = false), stale.result)
        assertNull(a.device(Mark.roundKey))
        assertTrue(a.runner.run(BeginRound(second.coach, callId, 0)) is Outcome.Committed)
        assertTrue(a.runner.run(EndTurn(second.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        assertEquals(listOf(null, null), listOf(a.device(EndTurn.runningTurnKey), a.device(Mark.roundKey)))
    }

    // A merge can leave the row naming another turn: an end lets go of its own alone, and a gone turn the same way.
    @Test fun anEndClearsTheRunningTurnOnlyWhenItNamesThatMessage() = twoPhones { a, _ ->
        val first = (a.runner.run(OpenTurn(question = "First")) as Outcome.Committed).result
        val second = (a.runner.run(OpenTurn(first.thread, question = "Second")) as Outcome.Committed).result
        assertEquals(second.coach.json, a.device(EndTurn.runningTurnKey))
        assertTrue(a.runner.run(EndTurn(first.coach, MessageState.interrupted)) is Outcome.Committed)
        assertEquals(second.coach.json, a.device(EndTurn.runningTurnKey))
        assertEquals(Outcome.Unchanged(Unit), a.runner.run(ForgetRunningTurn(first.coach)))
        assertEquals(second.coach.json, a.device(EndTurn.runningTurnKey))
        assertTrue(a.runner.run(ForgetRunningTurn(second.coach)) is Outcome.Committed)
        assertNull(a.device(EndTurn.runningTurnKey))
    }

    @Test fun aPictureRowGoesWhenItsTurnDidNotOpenOrNoMessageClaimsIt() = twoPhones { a, _ ->
        val row = CoachPictureRow("picture-1", "image/jpeg", 40, 30, 100)
        assertTrue(a.runner.run(KeepPicture(row)) is Outcome.Committed)
        assertEquals(row.json, a.device(CoachPictureRow.key("picture-1")))
        assertTrue(a.runner.run(ForgetPicture("picture-1")) is Outcome.Committed)
        assertNull(a.device(CoachPictureRow.key("picture-1")))

        assertTrue(a.runner.run(KeepPicture(row)) is Outcome.Committed)
        assertTrue(a.runner.run(KeepPicture(row.copy(id = "picture-2"))) is Outcome.Committed)
        assertTrue(a.runner.run(OpenTurn(question = "Look", pictures = listOf(Picture("picture-2", "image/jpeg", localOnly = true)))) is Outcome.Committed)
        a.engine.sync()
        assertTrue(a.runner.run(ForgetUnclaimedPictures()) is Outcome.Committed)
        assertNull(a.device(CoachPictureRow.key("picture-1")))
        assertEquals(row.copy(id = "picture-2").json, a.device(CoachPictureRow.key("picture-2")))
        assertEquals(Outcome.Unchanged(Unit), a.runner.run(ForgetUnclaimedPictures()))
    }

    // A message this build cannot read, as another surface or a later build writes one, might claim any row: the pass forgets nothing and says so, and once that message is gone the next pass forgets what no message claims.
    @Test fun aMessageThisBuildCannotReadHoldsTheSweepUntilItIsGone() = twoPhones { a, _ ->
        val unclaimed = CoachPictureRow("picture-1", "image/jpeg", 40, 30, 100)
        val claimed = row(picture(2))
        assertTrue(a.runner.run(KeepPicture(unclaimed)) is Outcome.Committed)
        assertTrue(a.runner.run(KeepPicture(claimed)) is Outcome.Committed)
        val turn = a.open("Look", pictures = listOf(picture(2)))
        a.engine.sync()
        val unreadable = RecordID("turnUnreadable01")
        val laterShape = mapOf("threadId" to turn.thread.record.json, "role" to Json.of("coach"), "text" to Json.of("Said without a moment."))
        assertTrue(a.engine.replica.commit(CoachMessage.scope, Gesture(listOf(Change.create(Gym.Types.message, NewID.Given(unreadable), laterShape)))) is CommitOutcome.Committed)
        assertEquals(Outcome.Refused(ForgetUnclaimedPictures.messageUnreadable), a.runner.run(ForgetUnclaimedPictures()))
        assertEquals(unclaimed.json, a.device(CoachPictureRow.key("picture-1")))
        assertTrue(a.engine.replica.commit(CoachMessage.scope, Gesture(listOf(Change.delete(Gym.Types.message, unreadable)))) is CommitOutcome.Committed)
        assertTrue(a.runner.run(ForgetUnclaimedPictures()) is Outcome.Committed)
        assertNull(a.device(CoachPictureRow.key("picture-1")))
        assertEquals(claimed.json, a.device(CoachPictureRow.key(picture(2).id)))
    }

    @Test fun theEntitiesAgreeWithTheRegistry() {
        val threadId = Id("thrdAAAAAAAAAAA1", CoachThread)
        RegistryCheck.entity(CoachThread, CoachThread(threadId, "How heavy today?"), CoachRules.book)
        val served = ReadServed.none.saw(1_799_020_800_000L)
        val call = AbilityCall(CallKey(null, "call-1"), "list_sessions", Json.objectOf(), AbilityCall.Outcome.Ok, listOf(RecordRef("proposal", RecordID("propA"))), RecordedRead.Ids(served))
        val counted = AbilityCall(CallKey(null, "call-2"), "get_session", null, AbilityCall.Outcome.Ok, read = RecordedRead.Counts(ReadTally(600, 1, 1)))
        val sample = CoachMessage(Id("turnAAAAAAAAAAA1", CoachMessage), threadId, CoachMessage.Role.coach, "rp_00000000000000000000000000000001", "Add 5 kg.",
            MessageState.completed, true, AbilityCall.receipt(listOf(call, counted)), listOf(call, counted), listOf(picture(1)), Instant(1_800_000_000_000))
        RegistryCheck.entity(CoachMessage, sample, CoachRules.book)
        assertEquals(sample, CoachMessage.decode(Fields(CoachMessage.type, sample.id.record, sample.fields())))
        val lifter = CoachMessage(sample.id, threadId, CoachMessage.Role.lifter, text = "How heavy today?", at = Instant(1_800_000_000_000))
        assertEquals(listOf("at", "role", "text", "threadId"), lifter.fields().keys.sorted())
        assertEquals(listOf(0, 1, 2, 2, 2, 2), MessageState.entries.map { it.rank })
        assertEquals(listOf(false, false, true, true, true, true), MessageState.entries.map { it.isWritersTerminal })
        assertThrows(IllegalArgumentException::class.java) { EndTurn(sample.id, MessageState.running) }
    }

    @Test fun aRecordThatCannotBeReadIsADecodeErrorAndAStateItDoesNotKnowReadsRunning() {
        val fields = mapOf("threadId" to Json.of("thrdAAAAAAAAAAA1"), "at" to Json.of(1), "role" to Json.of("coach"))
        fun decoding(values: Map<String, Json>) = CoachMessage.decode(Fields(CoachMessage.type, RecordID("turnAAAAAAAAAAA1"), values))
        fun refused(values: Map<String, Json>) = assertThrows(DecodeError::class.java) { decoding(values) }.let { "${it.field}: ${it.reason}" }
        assertEquals(MessageState.running, decoding(fields + ("state" to Json.of("paused"))).state)
        assertEquals(emptyList<AbilityCall>(), decoding(fields + ("calls" to Json.Null)).calls)
        assertEquals("role: not a role", refused(fields + ("role" to Json.of("agent"))))
        val call = mapOf("callId" to Json.of("c"), "name" to Json.of("n"), "outcome" to Json.of("ok"), "created" to Json.Arr(emptyList()), "read" to ReadServed.none.json)
        fun refusedCall(values: Map<String, Json>) = assertThrows(DecodeError::class.java) { AbilityCall.decode(Json.Obj(values.toList())) }.let { "${it.field}: ${it.reason}" }
        assertEquals(AbilityCall.Outcome.Refused(AbilityRefusal.refused), AbilityCall.decode(Json.Obj((call + ("outcome" to Json.of("a-code-of-a-later-build"))).toList())).outcome)
        assertEquals("outcome: not a string", refusedCall(call + ("outcome" to Json.of(1))))
        assertEquals("calls.created: absent", refusedCall(call - "created"))
        assertEquals("calls.created: not an id", refusedCall(call + ("created" to Json.array(Json.objectOf("t" to Json.of("note"), "id" to Json.of(1))))))
        assertEquals("calls.read: absent", refusedCall(call - "read"))
        assertEquals("calls.read.sessions: absent", refusedCall(call + ("read" to Json.objectOf())))
        assertEquals("calls.read.sets: not an id", refusedCall(call + ("read" to Json.objectOf("sessions" to Json.array(), "sets" to Json.array(Json.of(1)), "weeks" to Json.array()))))
        assertEquals("calls.read.weeks: not an integer", refusedCall(call + ("read" to Json.objectOf("sessions" to Json.array(), "sets" to Json.array(), "weeks" to Json.array(Json.of(1.5))))))
        assertEquals("calls.round: not a round", refusedCall(call + ("round" to Json.of("short"))))
    }

    // Calls or a receipt this build cannot read cost the message both, and nothing else: its words, state and pictures read as written, and it holds no calls.
    @Test fun aMessageWhoseCallsOrReceiptCannotBeReadHoldsItsWordsAlone() {
        val fields = mapOf("threadId" to Json.of("thrdAAAAAAAAAAA1"), "at" to Json.of(1), "role" to Json.of("coach"), "text" to Json.of("Add 5 kg."),
            "state" to Json.of("completed"), "truncated" to Json.of(true), "pictures" to Json.array(picture(1).json))
        fun decoding(values: Map<String, Json>) = CoachMessage.decode(Fields(CoachMessage.type, RecordID("turnAAAAAAAAAAA1"), values))
        val call = CallKey("round00000000000000001", "toolu_1").let { AbilityCall(it, "list_notes", Json.objectOf(), AbilityCall.Outcome.Ok) }
        val wordsAlone = CoachMessage(Id("turnAAAAAAAAAAA1", CoachMessage), Id("thrdAAAAAAAAAAA1", CoachThread), CoachMessage.Role.coach, text = "Add 5 kg.",
            state = MessageState.completed, truncated = true, pictures = listOf(picture(1)), at = Instant(1), malformed = true)
        val receipt = AbilityCall.receipt(listOf(call))
        assertEquals(wordsAlone.copy(malformed = false, calls = listOf(call), receipt = receipt), decoding(fields + ("calls" to Json.array(call.json)) + ("receipt" to receipt)))
        val unreadable = listOf(
            "calls" to Json.of("x"),
            "calls" to Json.array(Json.objectOf("callId" to Json.of("toolu_1"), "name" to Json.of("list_notes"), "outcome" to Json.of("ok"))),
            "calls" to Json.array(Json.Obj((call.json.obj() + ("round" to Json.of("not-a-round"))).toList())),
            "receipt" to Json.of(7),
            "receipt" to Json.objectOf("read" to ReadTally().json),
            "receipt" to Json.objectOf("read" to Json.objectOf("sessions" to Json.of("x")), "results" to Json.array()),
        )
        for (field in unreadable) {
            val other = if (field.first == "calls") "receipt" to receipt else "calls" to Json.array(call.json)
            assertEquals(field.toString(), wordsAlone, decoding(fields + field + other))
        }
    }

    @Test fun aTurnOpensInOneGestureSyncsWithoutItsDeviceRowsAndEndsWithItsReceipt() = twoPhones { a, b ->
        val keep = picture(1)
        a.runner.run(KeepPicture(row(keep)))
        val turn = a.open(pictures = listOf(keep))
        assertEquals(listOf(CoachThread(turn.thread, "How heavy today?")), a.threads())
        val coach = a.message(turn.coach)
        assertEquals(CoachMessage(turn.coach, turn.thread, CoachMessage.Role.coach, a.engine.engine.activeReplica(), at = coach.at), coach)
        assertEquals(CoachMessage(turn.lifter, turn.thread, CoachMessage.Role.lifter, text = "How heavy today?", pictures = listOf(keep), at = coach.at), a.message(turn.lifter))
        assertEquals(turn.coach.json, a.device(EndTurn.runningTurnKey))

        a.engine.sync()
        assertEquals(a.messages(), b.messages())
        assertEquals(a.threads(), b.threads())
        assertNull(b.device(EndTurn.runningTurnKey))
        assertNull(b.device(CoachPictureRow.key(keep.id)))

        val served = ReadServed.none.saw(1_799_020_800_000L)
        val read = AbilityCall(CallKey(null, "call-1"), "get_stats", Json.objectOf(), AbilityCall.Outcome.Ok, read = RecordedRead.Ids(served))
        assertEquals(read, (a.runner.run(RecordCall(turn.coach, read)) as Outcome.Committed).result)
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        val receipt = Json.objectOf("read" to ReadTally(0, 0, 1).json, "results" to Json.Arr(emptyList()))
        assertEquals(coach.copy(state = MessageState.completed, text = "Add 5 kg.", receipt = receipt, calls = listOf(read)), a.message(turn.coach))
        assertNull(a.device(EndTurn.runningTurnKey))
        assertEquals(keep.let(::row).json, a.device(CoachPictureRow.key(keep.id)))
        assertEquals(Outcome.Unchanged(a.message(turn.coach)), a.runner.run(EndTurn(turn.coach, MessageState.stopped)))

        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals(a.messages(), b.messages())
        assertEquals(MessageState.completed, b.message(turn.coach).state)
    }

    @Test fun aRefusedOpenOrEndWritesNothing() = twoPhones { a, _ ->
        val before = a.engine.engine.snapshot()
        val long = "é".repeat(4000) + "x"
        val tooLong = (a.runner.run(OpenTurn(question = long)) as Outcome.Refused).refusal as GymRefusal.Invalid
        assertEquals(Violation(CoachRules.question, Path("text"), Violation.Reason.TooLong(8_000, MeasureUnit.bytes, 8_001)).json, tooLong.violation.json)
        val blank = (a.runner.run(OpenTurn(question = " ")) as Outcome.Refused).refusal as GymRefusal.Invalid
        assertEquals(Violation(CoachRules.question, Path("text"), Violation.Reason.Blank).json, blank.violation.json)
        for (id in listOf("picture id", "picture/0001", "piçture0001")) {
            val notAnId = (a.runner.run(OpenTurn(question = "This?", pictures = listOf(Picture(id, "image/jpeg")))) as Outcome.Refused).refusal as GymRefusal.Invalid
            assertEquals(id, Violation(CoachRules.pictureId.path, Path("pictures.0.id"), Violation.Reason.Custom("notAnId")).json, notAnId.violation.json)
        }
        val absent = Id("thrdAAAAAAAAAAA1", CoachThread)
        assertEquals(gone(CoachThread.type, absent), (a.runner.run(OpenTurn(absent, "And then?")) as Outcome.Refused).refusal)
        assertEquals(before, a.engine.engine.snapshot())

        val turn = a.open()
        val opened = a.engine.engine.snapshot()
        assertEquals(gone(CoachMessage.type, turn.lifter), (a.runner.run(EndTurn(turn.lifter, MessageState.completed)) as Outcome.Refused).refusal)
        assertEquals(gone(CoachMessage.type, turn.lifter), (a.runner.run(FailTurn(turn.lifter)) as Outcome.Refused).refusal)
        assertEquals(opened, a.engine.engine.snapshot())
    }

    // The text a message holds of an answer: every U+0000 removed, which no record holds, then whole within its bound or cut there on a character boundary. The write that first holds it cut says `truncated`, and no write after takes it back, a shorter answer's end among them; the other phone and the server read it as written.
    @Test fun anAnswerIsHeldWithoutU0000AndCutAtItsBoundAndStaysTruncated() = twoPhones { a, b ->
        val turn = a.open()
        assertTrue(a.runner.run(StreamTurnText(turn.coach, "Add\u0000 5 kg")) is Outcome.Committed)
        assertEquals("Add 5 kg" to false, a.message(turn.coach).let { it.text to it.truncated })
        val past = "x" + "é".repeat(65_536)
        assertTrue(a.runner.run(StreamTurnText(turn.coach, past)) is Outcome.Committed)
        assertEquals("x" + "é".repeat(65_535) to true, a.message(turn.coach).let { it.text to it.truncated })
        assertEquals(Outcome.Unchanged(Unit), a.runner.run(StreamTurnText(turn.coach, past + "and more")))
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.completed, "Add\u0000 5 kg.")) is Outcome.Committed)
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals(Triple(MessageState.completed, "Add 5 kg.", true), b.message(turn.coach).let { Triple(it.state, it.text, it.truncated) })
    }

    // An answer its record holds cut stays truncated when its writer ends the turn interrupted with the words it holds, as a recovery or a seat change does.
    @Test fun anInterruptedEndOfACutAnswerKeepsTruncated() = twoPhones { a, _ ->
        val turn = a.open("Tell me everything")
        assertTrue(a.runner.run(StreamTurnText(turn.coach, "a".repeat(140_000))) is Outcome.Committed)
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.interrupted)) is Outcome.Committed)
        val ended = a.message(turn.coach)
        assertEquals(Triple(MessageState.interrupted, 131_072, true), Triple(ended.state, MeasureUnit.bytes.length(ended.text), ended.truncated))
    }

    // A turn nobody ends: another phone of the person's ends the running message `interrupted` once the rule finds the server's last change of it stale, writing its state alone. The phone whose mark names it leaves it to its own turn, a message the rule finds fresh or no longer running stands, and the writer's own end, arriving late, still wins.
    @Test fun aTurnNobodyEndsIsInterruptedByAnotherPhoneAndItsWritersEndStillWins() = twoPhones { a, b ->
        val turn = a.open()
        assertTrue(a.runner.run(StreamTurnText(turn.coach, "Add 5")) is Outcome.Committed)
        a.engine.sync()
        val changedAt = b.runner.read(CoachMessage.scope) { it.confirmed(CoachMessage, turn.coach)?.ru }
        assertNotNull(changedAt)
        val asked = mutableListOf<Long?>()
        fun sweep(on: Phone, stale: Boolean) = on.runner.run(InterruptStaleTurn(turn.coach) { at -> asked += at; stale })

        assertEquals(Outcome.Unchanged(false), sweep(a, stale = true))
        assertEquals(Outcome.Unchanged(false), sweep(b, stale = false))
        val running = b.message(turn.coach)
        assertTrue(sweep(b, stale = true) is Outcome.Committed)
        assertEquals(running.copy(state = MessageState.interrupted), b.message(turn.coach))
        assertEquals(Outcome.Unchanged(false), sweep(b, stale = true))
        assertEquals(listOf(changedAt, changedAt), asked)

        b.engine.sync()
        assertEquals(MessageState.interrupted, a.message(turn.coach).state)
        assertEquals(turn.coach.json, a.device(EndTurn.runningTurnKey))
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        a.engine.sync()
        assertEquals(listOf(MessageState.completed, MessageState.completed), listOf(a, b).map { it.message(turn.coach).state })
    }

    @Test fun theTextStreamsOnlyOntoThisReplicasMessageUntilItsWriterEndsIt() = twoPhones { a, b ->
        val turn = a.open()
        assertTrue(a.runner.run(StreamTurnText(turn.coach, "Add")) is Outcome.Committed)
        assertEquals("Add", a.message(turn.coach).text)
        assertEquals(Outcome.Unchanged(Unit), a.runner.run(StreamTurnText(turn.coach, "Add")))
        a.engine.sync()
        assertEquals("Add", b.message(turn.coach).text)

        val onAnother = b.engine.engine.snapshot()
        assertEquals(Outcome.Unchanged(Unit), b.runner.run(StreamTurnText(turn.coach, "Not mine")))
        assertEquals(onAnother, b.engine.engine.snapshot())

        assertTrue(b.runner.run(EndTurn(turn.coach, MessageState.interrupted)) is Outcome.Committed)
        b.engine.sync()
        assertEquals(MessageState.interrupted, a.message(turn.coach).state)
        assertTrue(a.runner.run(StreamTurnText(turn.coach, "Add 5")) is Outcome.Committed)
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.stopped)) is Outcome.Committed)
        assertEquals(Outcome.Unchanged(Unit), a.runner.run(StreamTurnText(turn.coach, "Late words")))
        assertEquals("Add 5", a.message(turn.coach).text)

        val absent = Id("turnAAAAAAAAAAA1", CoachMessage)
        assertEquals(gone(CoachMessage.type, absent), (a.runner.run(StreamTurnText(absent, "Add")) as Outcome.Refused).refusal)
        assertEquals(gone(CoachMessage.type, turn.lifter), (a.runner.run(StreamTurnText(turn.lifter, "Add")) as Outcome.Refused).refusal)
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals("Add 5", b.message(turn.coach).text)
    }

    @Test fun aWithdrawnTurnInANewThreadTakesTheThreadThePicturesAndTheRunningTurn() = twoPhones { a, b ->
        val kept = picture(1)
        a.runner.run(KeepPicture(row(kept)))
        val unsent = a.open(pictures = listOf(kept))
        assertEquals(listOf(kept.id), (a.runner.run(WithdrawTurn(unsent)) as Outcome.Committed).result)
        assertEquals(emptyList<CoachThread>(), a.threads())
        assertEquals(emptyList<CoachMessage>(), a.messages())
        assertNull(a.device(EndTurn.runningTurnKey))
        assertNull(a.device(CoachPictureRow.key(kept.id)))

        val sent = a.open("Sent first")
        a.engine.sync()
        assertEquals(2, b.messages().size)
        assertEquals(emptyList<String>(), (a.runner.run(WithdrawTurn(sent)) as Outcome.Committed).result)
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals(emptyList<CoachThread>(), b.threads())
        assertEquals(emptyList<CoachMessage>(), b.messages())

        assertEquals(emptyList<String>(), (a.runner.run(WithdrawTurn(sent)) as Outcome.Committed).result)
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
    }

    @Test fun aWithdrawnTurnInAThreadHoldingEarlierTurnsLeavesThem() = twoPhones { a, b ->
        val earlierPicture = picture(1)
        a.runner.run(KeepPicture(row(earlierPicture)))
        val earlier = a.open(pictures = listOf(earlierPicture))
        assertTrue(a.runner.run(EndTurn(earlier.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        val latePicture = picture(2)
        val inTheStore = picture(3, localOnly = false)
        a.runner.run(KeepPicture(row(latePicture)))
        val late = a.open("And now?", earlier.thread, listOf(latePicture))
        assertEquals(listOf(latePicture.id), (a.runner.run(WithdrawTurn(late)) as Outcome.Committed).result)
        assertEquals(listOf(CoachThread(earlier.thread, "How heavy today?")), a.threads())
        assertEquals(listOf(earlier.coach, earlier.lifter).sorted(), a.messages().map { it.id })
        assertEquals(row(earlierPicture).json, a.device(CoachPictureRow.key(earlierPicture.id)))
        assertNull(a.device(CoachPictureRow.key(latePicture.id)))
        assertNull(a.device(EndTurn.runningTurnKey))

        val held = a.open("And this?", earlier.thread, listOf(inTheStore))
        assertEquals(emptyList<String>(), (a.runner.run(WithdrawTurn(held)) as Outcome.Committed).result)
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals(a.messages(), b.messages())
    }

    @Test fun aDeletedConversationTakesEveryMessageAndPictureAndADeleteOfNothingChangesNothing() = twoPhones { a, b ->
        val first = picture(1)
        val second = picture(2)
        a.runner.run(KeepPicture(row(first)))
        a.runner.run(KeepPicture(row(second)))
        val turn = a.open(pictures = listOf(first))
        assertTrue(a.runner.run(EndTurn(turn.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        val next = a.open("And now?", turn.thread, listOf(second))
        assertTrue(a.runner.run(EndTurn(next.coach, MessageState.completed, "Rest.")) is Outcome.Committed)
        val other = a.open("Another conversation")
        assertTrue(a.runner.run(EndTurn(other.coach, MessageState.completed, "Yes.")) is Outcome.Committed)
        a.engine.sync()
        assertEquals(4 + 2, b.messages().size)

        val removed = (a.runner.run(DeleteConversation(turn.thread)) as Outcome.Committed).result
        assertEquals(setOf(first.id, second.id), removed.toSet())
        assertEquals(2, removed.size)
        assertNull(a.thread(turn.thread))
        assertEquals(listOf(other.coach, other.lifter).sorted(), a.messages().map { it.id })
        assertNull(a.device(CoachPictureRow.key(first.id)))
        assertNull(a.device(CoachPictureRow.key(second.id)))
        assertEquals(Outcome.Unchanged(emptyList<String>()), a.runner.run(DeleteConversation(turn.thread)))
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
        assertEquals(a.threads(), b.threads())
        assertEquals(a.messages(), b.messages())
        assertEquals(Outcome.Unchanged(emptyList<String>()), b.runner.run(DeleteConversation(turn.thread)))
    }

    // A conversation deleted mid-turn takes `runningTurn` with it; one deleted beside the turn leaves it.
    @Test fun aDeletedConversationClearsARunningTurnThatNamesItsMessage() = twoPhones { a, _ ->
        val other = a.open("Another conversation")
        assertTrue(a.runner.run(EndTurn(other.coach, MessageState.completed, "Yes.")) is Outcome.Committed)
        val turn = a.open()
        assertTrue(a.runner.run(DeleteConversation(other.thread)) is Outcome.Committed)
        assertEquals(turn.coach.json, a.device(EndTurn.runningTurnKey))
        assertTrue(a.runner.run(DeleteConversation(turn.thread)) is Outcome.Committed)
        assertNull(a.device(EndTurn.runningTurnKey))
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
    }

    // Another phone deleted the conversation: the turn's end finds no message, and withdrawing it still clears `runningTurn`, so the next launch finds no turn to sweep.
    @Test fun aTurnWhoseConversationWentElsewhereStillWithdraws() = twoPhones { a, b ->
        val turn = a.open()
        a.engine.sync()
        assertTrue(b.runner.run(DeleteConversation(turn.thread)) is Outcome.Committed)
        b.engine.sync()
        assertNull(a.thread(turn.thread))
        assertEquals(turn.coach.json, a.device(EndTurn.runningTurnKey))
        assertEquals(gone(CoachMessage.type, turn.coach), (a.runner.run(EndTurn(turn.coach, MessageState.stopped)) as Outcome.Refused).refusal)
        assertEquals(emptyList<String>(), (a.runner.run(WithdrawTurn(turn)) as Outcome.Committed).result)
        assertNull(a.device(EndTurn.runningTurnKey))
        a.engine.sync()
        assertEquals(emptyList<Any>(), a.engine.notices("gym"))
    }

    // Coach §9.1: the state merges by rank whatever its stamp. A device created first sends first, so the phone made second is the writer whose older answer lands after the other's newer interrupted.
    @Test fun aWritersTerminalBeatsAnotherDevicesInterruptedWhicheverLandsFirst() = twoPhones { other, writer ->
        val first = writer.open()
        writer.engine.sync()
        val read = AbilityCall(CallKey(null, "call-1"), "get_stats", Json.objectOf(), AbilityCall.Outcome.Ok, read = RecordedRead.Ids(ReadServed.none.saw(1_799_020_800_000L)))
        assertTrue(writer.runner.run(RecordCall(first.coach, read)) is Outcome.Committed)
        assertTrue(writer.runner.run(EndTurn(first.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        writer.engine.advance(1_000)
        assertTrue(other.runner.run(EndTurn(first.coach, MessageState.interrupted)) is Outcome.Committed)
        assertEquals(MessageState.interrupted, other.message(first.coach).state)
        other.engine.sync()
        assertEquals(emptyList<Any>(), writer.engine.notices("gym"))
        assertEquals(emptyList<Any>(), other.engine.notices("gym"))
        assertEquals(MessageState.completed, writer.message(first.coach).state)
        assertEquals("Add 5 kg.", writer.message(first.coach).text)
        assertEquals(listOf(read), writer.message(first.coach).calls)
        assertEquals(writer.message(first.coach), other.message(first.coach))

        val second = writer.open("And now?", first.thread)
        writer.engine.sync()
        assertTrue(writer.runner.run(EndTurn(second.coach, MessageState.stopped, "Stopped.")) is Outcome.Committed)
        writer.engine.sync()
        assertEquals(MessageState.stopped, other.message(second.coach).state)
        assertEquals(Outcome.Unchanged(other.message(second.coach)), other.runner.run(EndTurn(second.coach, MessageState.interrupted)))
        assertEquals(writer.message(second.coach), other.message(second.coach))
    }

    @Test fun aServerRefusalOfAnotherDevicesInterruptedAfterAWritersTerminalIsItsNoticeAlone() = twoPhones { writer, other ->
        val turn = writer.open()
        writer.engine.sync()
        assertTrue(writer.runner.run(EndTurn(turn.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
        assertTrue(other.runner.run(EndTurn(turn.coach, MessageState.interrupted)) is Outcome.Committed)
        writer.engine.sync()
        assertEquals(emptyList<Any>(), writer.engine.notices("gym"))
        val notice = other.engine.notices("gym").single()
        assertEquals(RefusalCode(Gym.Codes.messageFinal), notice.code)
        assertEquals(MessageState.completed, other.message(turn.coach).state)
        assertEquals("Add 5 kg.", other.message(turn.coach).text)
    }

    @Test fun aSignedOutPhoneHoldsItsConversationWithoutAServerToAsk() = runBlocking<Unit> {
        SteppedEngine(SyncSchema.registry, 1_800_000_000_000L, account = null, rules = GymServerRules()).use { engine ->
            withActionContext { context ->
                val phone = Phone(engine, context)
                val turn = phone.open()
                assertEquals(engine.engine.activeReplica(), phone.message(turn.coach).replica)
                assertTrue(phone.runner.run(StreamTurnText(turn.coach, "Add")) is Outcome.Committed)
                assertTrue(phone.runner.run(EndTurn(turn.coach, MessageState.completed, "Add 5 kg.")) is Outcome.Committed)
                engine.sync()
                assertEquals(emptyList<Any>(), engine.notices("gym"))
                assertEquals(MessageState.completed, phone.message(turn.coach).state)
                assertEquals(Json.objectOf(), engine.server.snapshot()["rows"] ?: Json.objectOf())
            }
        }
    }

    @Test fun aMessagesBoundsAreMeasuredInBytesOfItsJcs() {
        val message = CoachMessage(Id("turnAAAAAAAAAAA1", CoachMessage), Id("thrdAAAAAAAAAAA1", CoachThread), CoachMessage.Role.coach, "rp_00000000000000000000000000000001", at = Instant(1))
        val moment = Moment(Instant(1), FixedZone(0))
        val empty = AbilityCall(CallKey(null, "c"), "n", Json.objectOf("pad" to Json.of("")), AbilityCall.Outcome.Ok)
        val room = CoachRules.maxCallsBytes - message.copy(calls = listOf(empty)).callsBytes
        val full = empty.copy(input = Json.objectOf("pad" to Json.of("é".repeat(room / 2) + "x".repeat(room % 2))))
        assertEquals(CoachRules.maxCallsBytes, message.copy(calls = listOf(full)).callsBytes)
        Valid(message.copy(calls = listOf(full)), CoachMessage, listOf("calls"), moment)
        val over = empty.copy(input = Json.objectOf("pad" to Json.of("é".repeat(room / 2) + "x".repeat(room % 2 + 1))))
        val violation = assertThrows(Violation::class.java) { Valid(message.copy(calls = listOf(over)), CoachMessage, listOf("calls"), moment) }
        assertEquals(Violation("message.calls", Path("calls"), Violation.Reason.TooLong(32_768, MeasureUnit.bytes, 32_769)).json, violation.json)
    }

    @Test fun aPictureRowHoldsItsMetadataAlone() = twoPhones { a, _ ->
        val kept = CoachPictureRow("picture00000001", "image/jpeg", 4032, 3024, 5_242_880)
        assertTrue(a.runner.run(KeepPicture(kept)) is Outcome.Committed)
        val stored = a.device("picture:picture00000001")
        assertEquals(Json.objectOf("mediaType" to Json.of("image/jpeg"), "width" to Json.of(4032), "height" to Json.of(3024), "bytes" to Json.of(5_242_880)), stored)
        assertEquals(kept, CoachPictureRow.decode(kept.id, stored))
        assertNull(CoachPictureRow.decode(kept.id, null))
        assertNull(CoachPictureRow.decode(kept.id, Json.of("base64")))
        assertNull(CoachPictureRow.decode(kept.id, Json.objectOf("mediaType" to Json.of("image/jpeg"))))
    }

    @Test fun aReadPastTheCallsBoundIsRecordedAsCountsOnARealMessageAndTheReceiptSaysSo() {
        fun served(workout: Int): ReadServed {
            val startedAt = Instant(1_700_000_000_000 + workout * 7L * 86_400_000)
            val id = Id("ses" + workout.toString().padStart(13, '0'), Session)
            val session = Session(id, startedAt, Instant(startedAt.ms + 3_600_000), "finish")
            return (0 until 600).fold(ReadServed.none.saw(session)) { read, n ->
                read.saw(TrainingSet(Id("set" + (workout * 600 + n).toString().padStart(13, '0'), TrainingSet), id, Id("bench-press", Exercise), 60.0, 5, completedAt = startedAt, setNumber = n + 1))
            }
        }
        var message = CoachMessage(Id("turnAAAAAAAAAAA1", CoachMessage), Id("thrdAAAAAAAAAAA1", CoachThread), CoachMessage.Role.coach, "rp_00000000000000000000000000000001", at = Instant(1))
        for (workout in 0 until 3) {
            val call = AbilityCall(CallKey(null, "call-$workout"), "get_session", Json.objectOf("sessionId" to Json.of("ses$workout")), AbilityCall.Outcome.Ok, read = RecordedRead.Ids(served(workout)))
            message = message.copy(calls = message.calls + message.recorded(call)!!)
        }
        assertEquals(listOf(RecordedRead.Ids(served(0)), RecordedRead.Ids(served(1)), RecordedRead.Counts(ReadTally(600, 1, 1))), message.calls.map { it.read })
        assertEquals(listOf(false, false, true), message.calls.map { it.input == null })
        assertTrue(message.callsBytes <= CoachRules.maxCallsBytes)
        assertEquals(message.calls[2], AbilityCall.decode(message.calls[2].json))
        val again = AbilityCall(CallKey(null, "call-3"), "get_session", Json.objectOf(), AbilityCall.Outcome.Ok, read = RecordedRead.Ids(served(0)))
        assertEquals(again.copy(read = RecordedRead.Ids(ReadServed.none)), message.recorded(again))
        assertEquals(Json.objectOf("read" to ReadTally(1800, 3, 3).json, "results" to Json.Arr(emptyList()), "truncated" to Json.of(true)), AbilityCall.receipt(message.calls))
    }

    @Test fun aReadHoldsEachRowOnceInOrderAndServesNoSharedState() {
        val monday = 1_799_020_800_000L
        val mondayBefore = monday - 604_800_000
        val late = Session(Id("sesB", Session), Instant(monday + 5_000))
        val early = Session(Id("sesA", Session), Instant(mondayBefore + 5_000))
        val set = TrainingSet(Id("set1", TrainingSet), late.id, Id("bench-press", Exercise), 60.0, 5, completedAt = Instant(monday + 6_000))
        val read = ReadServed.none.saw(late).saw(early).saw(late).saw(set).saw(set)
        assertEquals(Json.objectOf("sessions" to Json.array(Json.of("sesA"), Json.of("sesB")), "sets" to Json.array(Json.of("set1")),
            "weeks" to Json.array(Json.of(mondayBefore), Json.of(monday))), read.json)
        assertEquals(ReadTally(1, 2, 2), read.tally)
        assertEquals(read, ReadServed.decode(read.json))
        assertTrue(ReadServed.none.isEmpty)
        assertEquals(read, read.saw(read))
        assertEquals(read, ReadServed.none.saw(read))
        val rest = read.without(ReadServed.none.saw(early))
        assertEquals(listOf(late.id), rest.sessions)
        assertEquals(listOf(set.id), rest.sets)
        assertEquals(listOf(monday), rest.weeks)
        assertTrue(read.without(read).isEmpty)
    }

    @Test fun messagesReadInTheOrderTheyWereSaid() {
        val thread = Id("thrdAAAAAAAAAAA1", CoachThread)
        val coachFirstById = CoachMessage(Id("aaaaaaaa", CoachMessage), thread, CoachMessage.Role.coach, at = Instant(5))
        val lifterLaterById = CoachMessage(Id("zzzzzzzz", CoachMessage), thread, CoachMessage.Role.lifter, at = Instant(5))
        val earlier = CoachMessage(Id("mmmmmmmm", CoachMessage), thread, CoachMessage.Role.coach, at = Instant(1))
        val sameMoment = CoachMessage(Id("bbbbbbbb", CoachMessage), thread, CoachMessage.Role.coach, at = Instant(5))
        assertEquals(listOf(earlier, lifterLaterById, coachFirstById, sameMoment), listOf(sameMoment, coachFirstById, lifterLaterById, earlier).inOrder)
    }

    private fun conversation(vararg turns: Triple<String, String, MessageState>): List<CoachMessage> {
        val thread = Id("thrdAAAAAAAAAAA1", CoachThread)
        return turns.flatMapIndexed { n, (question, answer, state) -> listOf(
            CoachMessage(Id("lifter%04d".format(n), CoachMessage), thread, CoachMessage.Role.lifter, text = question, at = Instant(n * 10L)),
            CoachMessage(Id("coach%04d".format(n), CoachMessage), thread, CoachMessage.Role.coach, text = answer, state = state, at = Instant(n * 10L)),
        ) }
    }

    @Test fun theHistoryTakesTheNewestCompletedTurnsOldestFirstWithinItsBounds() {
        val messages = conversation(Triple("q0", "a0", MessageState.completed), Triple("q1", "partial", MessageState.interrupted),
            Triple("q2", "a2", MessageState.completed), Triple("q3", "", MessageState.running))
        val sending = messages.last().id
        assertEquals(listOf("q0", "a0", "q2", "a2"), messages.history(sending).map { it.text })
        assertEquals(listOf(CoachMessage.Role.lifter, CoachMessage.Role.coach, CoachMessage.Role.lifter, CoachMessage.Role.coach), messages.history(sending).map { it.role })
        assertEquals(listOf("q2", "a2"), messages.history(sending, turns = 1).map { it.text })
        assertEquals(emptyList<String>(), messages.history(sending, turns = 0).map { it.text })
        assertEquals(listOf("q2", "a2"), messages.history(sending, bytes = 4).map { it.text })
        assertEquals(emptyList<String>(), messages.history(sending, bytes = 3).map { it.text })

        val wide = conversation(Triple("é", "é", MessageState.completed), Triple("éé", "éé", MessageState.completed))
        assertEquals(listOf("éé", "éé"), wide.history(Id("none0000", CoachMessage), bytes = 8).map { it.text })
        assertEquals(emptyList<String>(), wide.history(Id("none0000", CoachMessage), bytes = 7).map { it.text })

        val many = conversation(*Array(30) { Triple("q$it", "a$it", MessageState.completed) })
        assertEquals((6 until 30).flatMap { listOf("q$it", "a$it") }, many.history(Id("none0000", CoachMessage)).map { it.text })
        val inFlight = many.last().id
        assertEquals((5 until 29).flatMap { listOf("q$it", "a$it") }, many.history(inFlight).map { it.text })
    }

    // Coach §4.1 step 5: the message being sent and the lifter message before it, no further back.
    @Test fun theContextPicturesAreThoseOfTheMessageBeingSentAndTheOneBeforeIt() {
        val first = picture(1)
        val second = picture(2)
        val third = picture(3)
        fun asked(vararg pictures: Picture?) = conversation(*Array(pictures.size) { Triple("q$it", "a$it", MessageState.completed) }).mapIndexed { index, message ->
            if (message.role == CoachMessage.Role.lifter) message.copy(pictures = listOfNotNull(pictures[index / 2])) else message
        }
        fun sending(messages: List<CoachMessage>) = messages.last { it.role == CoachMessage.Role.lifter }.id

        val allThree = asked(first, second, third)
        assertEquals(listOf(third, second), allThree.contextPictures(sending(allThree)))
        assertEquals(listOf(third), allThree.contextPictures(sending(allThree), limit = 1))
        val previousOnly = asked(first, second, null)
        assertEquals(listOf(second), previousOnly.contextPictures(sending(previousOnly)))
        val noneNearby = asked(first, null, null)
        assertEquals(emptyList<Picture>(), noneNearby.contextPictures(sending(noneNearby)))
        val alone = asked(first)
        assertEquals(listOf(first), alone.contextPictures(sending(alone)))
        assertEquals(emptyList<Picture>(), allThree.contextPictures(Id("none0000", CoachMessage)))
    }
}
