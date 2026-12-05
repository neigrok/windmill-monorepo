package works.windmill.sync.engine

import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test
import works.windmill.sync.api.*
import works.windmill.sync.core.*
import works.windmill.sync.core.Command
import works.windmill.sync.core.RecordID

class EngineHooksTests {
    private val registry = Registry(Json.parse(File(System.getProperty("windmill.contract"), "sync/probe.registry.json").readBytes()))
    private val scope = ScopeRef.product("probe")
    private val timing = RequestTiming(ClockReading(5_000, 5_000, "boot"), ClockReading(5_000, 5_000, "boot"))
    private fun engine(writes: IntentResultDeviceWrites = { _, _, _, _, _ -> emptyList() },
        rewrite: DeviceValueRewrite = { _, _, value, _, _, _ -> value }, rename: DeviceKeyRename = { _, key, _, _, _ -> key },
        merge: DeviceRowMerge = { _, _, kept, _ -> kept }, telemetry: EngineTelemetry = NoEngineTelemetry) = Engine.memory(registry,
        clock = object : EngineClock { override fun now() = 5_000L }, actor = "r_aaaaaaaaaaaa",
        deviceHooks = DeviceHooks(rewriteValue = rewrite, renameKey = rename, mergeRow = merge, intentResultWrites = writes),
        telemetry = telemetry).also { it.signIn("A", mapOf("probe" to false)) }
    private fun number(engine: Engine): Json {
        engine.commit(scope, Gesture(emptyList(), command = Command("probe.start", Json.objectOf(
            "id" to Json.of("run00001"), "startedAt" to Json.of(5_000), "join" to Json.of(false))),
            predict = listOf(Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("Run")))),
            local = listOf(DeviceWrite("rack", Json.objectOf("run" to Json.of("run00001"))))))
        return engine.nextPush()!!
    }
    private fun response(request: Json, refused: Boolean = false, write: Boolean = false): SyncResponse {
        val n = request.member("intents").arr().single().member("n")
        val result = if (refused) Json.objectOf("n" to n, "s" to Json.of("refused"), "code" to Json.of("invalid"))
        else Json.objectOf("n" to n, "s" to Json.of("ok"), "seq" to Json.of(1)).with("write" to if (write)
            Json.array(Json.objectOf("t" to Json.of("run"), "id" to Json.of("run00002"), "from" to Json.of("run00001"), "f" to Json.objectOf())) else null)
        return SyncResponse(200, Json.objectOf("epoch" to Json.of("ep-1"), "as" to Json.of("A"), "lastN" to n, "results" to Json.array(result)))
    }

    private fun saveDelta(engine: Engine) {
        val gesture = Gesture(listOf(Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("Run")))),
            local = listOf(DeviceWrite("rack", Json.of("pending"))))
        gesture.gestureId = "delta-create"
        assertTrue(engine.commit(scope, gesture) is CommitOutcome.Committed)
    }

    @Test fun deltaVerdictsAndDeviceWritesSurviveCommitFailureAndACrashWithoutReplayingTheHook() {
        for (refused in listOf(false, true)) {
            var calls = 0
            lateinit var instance: Engine
            val writes: IntentResultDeviceWrites = { intent, result, epoch, gestureId, rows ->
                assertNull(intent.command)
                assertEquals(listOf(RecordKey("run", RecordID("run00001"))), intent.deltas.map { it.key })
                assertEquals("delta-create", gestureId)
                assertEquals(1L, result.n)
                assertEquals("ep-1", epoch)
                assertEquals(mapOf("rack" to Json.of("pending")), rows)
                if (++calls == 1) instance.failNextCommit()
                listOf(DeviceWrite("rack", Json.of(if (result.verdict is PushResult.Verdict.Refused) "refused" else "accepted")))
            }
            instance = engine(writes = writes)
            instance.use { local ->
                saveDelta(local)
                val request = local.nextPush()!!
                val before = local.snapshot()
                assertThrows(CommitFailure::class.java) { local.onPushResponse(request, response(request, refused), timing) }
                assertEquals(before, local.snapshot())
                local.crashAfterTransactions(2)
                assertThrows(EngineCrash::class.java) { local.onPushResponse(request, response(request, refused), timing) }
                Engine.memory(registry, local.snapshot(), deviceHooks = DeviceHooks(intentResultWrites = writes)).use { reopened ->
                    assertEquals(Json.of(if (refused) "refused" else "accepted"), reopened.read(scope) { it.device("rack") })
                    assertEquals(if (refused) emptyList<String>() else listOf("acked"), reopened.device.current().entries().map { it.state })
                    assertEquals(if (refused) listOf("invalid") else emptyList<String>(), reopened.device.current().notices.map { it.member("code").str() })
                    assertEquals(1L, reopened.device.current().meta.member("ackThrough").long())
                    reopened.onPushResponse(request, response(request, refused), timing)
                    assertEquals(2, calls)
                }
            }
        }
    }

    @Test fun changedEpochSuccessPersistsItsReceiptAndMapWithRecoveryOrRollsBackTogether() {
        val events = LinkedBlockingQueue<EngineEvent>()
        var calls = 0
        val writes: IntentResultDeviceWrites = { _, result, epoch, _, _ ->
            calls++
            assertTrue(result.verdict is PushResult.Verdict.Ok)
            assertEquals("ep-2", epoch)
            listOf(DeviceWrite("rack", Json.of("accepted")))
        }
        engine(writes, telemetry = EngineTelemetry { events.add(it) }).use { local ->
            local.write { it.meta = it.meta.with("serverEpoch" to Json.of("ep-1")) }
            val request = number(local)
            val response = response(request, write = true).let { it.copy(body = it.body!!.with("epoch" to Json.of("ep-2"), "serverTime" to Json.of(5_000))) }
            val before = local.snapshot()
            local.failNextCommit()
            assertEquals(CommitFailure.Kind.storeFailure,
                assertThrows(CommitFailure::class.java) { local.onPushResponse(request, response, timing) }.kind)
            assertEquals(before, local.snapshot())
            var failure: EngineEvent? = null
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (failure == null && System.nanoTime() < deadline) {
                events.poll(100, TimeUnit.MILLISECONDS)?.let { if (it.outcome == EngineOutcome.failure) failure = it }
            }
            assertEquals(EngineEvent(EngineOperation.storage, EngineOutcome.failure, "store-failure"), failure)
            local.crashAfterTransactions(1)
            assertThrows(EngineCrash::class.java) { local.onPushResponse(request, response, timing) }
            Engine.memory(registry, local.snapshot(), deviceHooks = DeviceHooks(intentResultWrites = writes)).use { reopened ->
                assertEquals(Json.of("accepted"), reopened.read(scope) { it.device("rack") })
                val replica = reopened.device.current()
                assertEquals(Json.of("ep-2"), replica.meta["serverEpoch"])
                assertEquals(Json.of(0), replica.meta["ackThrough"])
                assertEquals(Json.of(1), replica.meta["nextN"])
                val entry = replica.entries().single()
                assertEquals("acked", entry.state)
                assertEquals(Json.of("ep-2"), entry.json["resultEpoch"])
                assertEquals(Json.parse("""[{"t":"run","from":"run00001","id":"run00002"}]"""), entry.json["writeTargets"])
                assertTrue(replica.notices.isEmpty())
                assertNull(reopened.nextPush())
                reopened.onPushResponse(request, response, timing)
                assertEquals(2, calls)
            }
        }
    }

    @Test fun terminalWireRefusalsAndOutgrownDeltasUpdateTheirJournalWithoutACommand() {
        for ((status, code) in listOf(400 to "invalid", 413 to "too-large")) {
            var calls = 0
            engine(writes = { intent, result, _, gestureId, rows ->
                calls++
                assertNull(intent.command)
                assertEquals("delta-create", gestureId)
                assertEquals(1L, result.n)
                assertEquals(RefusalCode(code), (result.verdict as PushResult.Verdict.Refused).code)
                assertEquals(mapOf("rack" to Json.of("pending")), rows)
                listOf(DeviceWrite("rack", Json.of(code)))
            }).use { local ->
                saveDelta(local)
                val request = local.nextPush()!!
                local.onPushResponse(request, SyncResponse(status), timing)
                assertEquals(1, calls)
                assertEquals(Json.of(code), local.read(scope) { it.device("rack") })
                assertTrue(local.device.current().entries().isEmpty())
                assertEquals(listOf(code), local.device.current().notices.map { it.member("code").str() })
            }
        }
        val snapshot = engine().use { local -> saveDelta(local); local.snapshot() }
        var calls = 0
        Engine.memory(registry, snapshot, pushMaxBytes = 1, deviceHooks = DeviceHooks(intentResultWrites = { intent, result, _, gestureId, rows ->
            calls++
            assertNull(intent.command)
            assertNull(intent.n)
            assertEquals("delta-create", gestureId)
            assertEquals(0L, result.n)
            assertEquals(RefusalCode.tooLarge, (result.verdict as PushResult.Verdict.Refused).code)
            assertEquals(mapOf("rack" to Json.of("pending")), rows)
            listOf(DeviceWrite("rack", Json.of("too-large")))
        })).use { reopened ->
            assertNull(reopened.nextPush())
            assertEquals(1, calls)
            assertEquals(Json.of("too-large"), reopened.read(scope) { it.device("rack") })
            assertTrue(reopened.device.current().entries().isEmpty())
            assertEquals(listOf("too-large"), reopened.device.current().notices.map { it.member("code").str() })
        }
    }

    @Test fun aBornOnlyPrerequisiteThatExceedsTheFinalPushLimitRollsBackTheCommandAndJournal() {
        engine().use { normal ->
            normal.commit(scope, Gesture(listOf(Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("Run"))))))
            val source = normal.snapshot()
            val gesture = Gesture(listOf(Change.update("run", RecordID("run00001"))),
                command = Command("probe.start", Json.objectOf("id" to Json.of("run00002"), "startedAt" to Json.of(5_000), "join" to Json.of(false))),
                local = listOf(DeviceWrite("rack", Json.of("original source"))))
            normal.commit(scope, gesture)
            val cap = widestBytes(normal.device.current(), normal.device.current().entries().last().intent)
            Engine.memory(registry, source, clock = object : EngineClock { override fun now() = 5_000L },
                actor = "r_aaaaaaaaaaaa", pushMaxBytes = cap).use { limited ->
                val before = limited.snapshot()
                val failure = assertThrows(CommitFailure::class.java) { limited.commitWithPrerequisites(scope) { gesture to Unit } }
                assertEquals("too-large", failure.description); assertEquals(before, limited.snapshot())
                assertNull(limited.read(scope) { it.device("rack") })
            }
        }
    }

    @Test fun packagingNeverRetiresAGestureWithAnotherWorkoutsAuthoredRecords() {
        Engine.memory(registry, clock = object : EngineClock { override fun now() = 5_000L }, actor = "r_aaaaaaaaaaaa").use { e ->
            e.commit(scope, Gesture(listOf(
                Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("First"))),
                Change.create("run", NewID.Given(RecordID("run00002")), mapOf("label" to Json.of("Second")))), atomic = true))
            val before = e.snapshot()
            val failure = assertThrows(CommitFailure::class.java) { e.commitWithPrerequisites(scope) { context ->
                val selected = e.unsubmittedGestures(context, scope, setOf(RecordKey("run", RecordID("run00001"))))
                Gesture(emptyList(), supersede = selected, local = listOf(DeviceWrite("rack", Json.of("original source")))) to Unit
            } }
            assertEquals("supersede-mixed", failure.description); assertEquals(before, e.snapshot())
            assertNull(e.read(scope) { it.device("rack") })
        }
    }

    @Test fun intentResultReceivesDeviceSnapshotAndCommitsItsWritesWithTheVerdict() {
        var calls = 0
        engine(writes = { intent, result, epoch, gestureId, rows ->
            calls++
            assertEquals("probe.start", intent.command!!.name)
            assertTrue(gestureId.isNotBlank())
            assertEquals(1L, result.n)
            assertEquals("ep-1", epoch)
            assertEquals(mapOf("rack" to Json.objectOf("run" to Json.of("run00001"))), rows)
            listOf(DeviceWrite("rack", Json.objectOf("saved" to Json.of(true))))
        }).use { engine ->
            val request = number(engine)
            engine.onPushResponse(request, response(request), timing)
            assertEquals(1, calls)
            assertEquals("acked", engine.device.current().entries().single().state)
            assertEquals(Json.objectOf("saved" to Json.of(true)), engine.read(scope) { it.device("rack") })
            assertEquals(1L, engine.device.current().meta.member("ackThrough").long())
        }
    }

    @Test fun refusedCommandMayDeleteItsDeviceStateInTheSameResultTransaction() {
        engine(writes = { _, result, _, _, _ ->
            assertTrue(result.verdict is PushResult.Verdict.Refused)
            listOf(DeviceWrite("rack", null))
        }).use { engine ->
            val request = number(engine)
            engine.onPushResponse(request, response(request, refused = true), timing)
            assertNull(engine.read(scope) { it.device("rack") })
            assertTrue(engine.device.current().entries().isEmpty())
            assertEquals("invalid", engine.device.current().notices.single().member("code").str())
        }
    }

    @Test fun undeclaredDeviceKeyIsTheHooksFailureAndRollsBackEveryEarlierHookWrite() {
        engine(writes = { _, _, _, _, _ -> listOf(DeviceWrite("rack", Json.of("changed")), DeviceWrite("private-key", Json.of(true))) }).use { engine ->
            val request = number(engine)
            val before = engine.snapshot()
            val failure = assertThrows(ProductHookFailure::class.java) { engine.onPushResponse(request, response(request), timing) }
            assertEquals(CommitFailure.malformed("device-key"), failure.cause)
            assertEquals(before, engine.snapshot())
        }
    }

    @Test fun failedResultCommitRollsBackDeviceWritesAndCanRetryTheSameSentCommand() {
        var calls = 0
        lateinit var instance: Engine
        instance = engine(writes = { _, _, _, _, _ ->
            if (++calls == 1) (instance.store as MemoryStore).failNextCommit = true
            listOf(DeviceWrite("rack", Json.objectOf("saved" to Json.of(true))))
        })
        instance.use { engine ->
            val request = number(engine)
            val before = engine.snapshot()
            val failure = assertThrows(CommitFailure::class.java) { engine.onPushResponse(request, response(request), timing) }
            assertEquals(CommitFailure.Kind.storeFailure, failure.kind)
            assertEquals(before, engine.snapshot())
            engine.onPushResponse(request, response(request), timing)
            assertEquals(2, calls)
            assertEquals("acked", engine.device.current().entries().single().state)
            assertEquals(Json.objectOf("saved" to Json.of(true)), engine.read(scope) { it.device("rack") })
        }
    }

    @Test fun throwingFoldedCommandHookRollsBackSourceRefusalDependentsAndDeviceJournal() {
        val failure = IllegalStateException("journal unavailable")
        var fail = true
        engine(writes = callback@ { intent, result, _, _, rows ->
            val command = intent.command ?: return@callback emptyList()
            assertEquals("probe.end", command.name)
            assertEquals(0L, result.n)
            assertEquals(RefusalCode.parentDead, (result.verdict as PushResult.Verdict.Refused).code)
            assertEquals(Json.of(true), rows.getValue("rack").member("pending"))
            if (fail) throw failure
            listOf(DeviceWrite("rack", Json.objectOf("refused" to Json.of("parent-dead"))))
        }).use { engine ->
            assertTrue(engine.commit(scope, Gesture(listOf(Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("Run")))),
                local = listOf(DeviceWrite("rack", Json.objectOf("pending" to Json.of(true)))))) is CommitOutcome.Committed)
            assertTrue(engine.commit(scope, Gesture(emptyList(), command = Command("probe.end", Json.objectOf(
                "runId" to Json.of("run00001"), "endedAt" to Json.of(5_000))))) is CommitOutcome.Committed)
            val request = engine.nextPush(1)!!
            val before = engine.snapshot()
            assertSame(failure, assertThrows(ProductHookFailure::class.java) { engine.onPushResponse(request, response(request, refused = true), timing) }.cause)
            assertEquals(before, engine.snapshot())
            assertEquals(listOf("sent", "ready"), engine.device.current().entries().map { it.state })
            fail = false
            engine.onPushResponse(request, response(request, refused = true), timing)
            assertTrue(engine.device.current().entries().isEmpty())
            assertEquals(Json.objectOf("refused" to Json.of("parent-dead")), engine.read(scope) { it.device("rack") })
        }
    }

    @Test fun writeMapRewritesTheDeviceValueAfterApplyingIntentResultWrites() {
        var calls = 0
        engine(writes = { _, _, _, _, _ -> listOf(DeviceWrite("rack", Json.objectOf("run" to Json.of("run00001"), "saved" to Json.of(true)))) },
            rewrite = { product, key, value, type, from, to ->
                calls++
                assertEquals("probe", product); assertEquals("rack", key); assertEquals("run", type)
                assertEquals(RecordID("run00001"), from); assertEquals(RecordID("run00002"), to)
                assertEquals(Json.of(true), value.member("saved"))
                value.with("run" to to.json)
            }).use { engine ->
            val request = number(engine)
            engine.onPushResponse(request, response(request, write = true), timing)
            assertEquals(1, calls)
            assertEquals(Json.objectOf("run" to Json.of("run00002"), "saved" to Json.of(true)), engine.read(scope) { it.device("rack") })
            assertEquals(RecordID("run00002"), engine.device.current().entries().single().predict.single().key.id)
        }
    }

    // §7.3 Device rows: the values the journal keeps of a row an Undo takes back follow the hook's rewrite, so the row still reads what the act
    // wrote and the Undo puts it back.
    @Test fun writeMapRewritesTheJournaledDeviceRowsAlike() {
        engine(rewrite = { _, key, value, type, from, to -> if (key == "rack" && type == "run" && value["run"] == from.json) value.with("run" to to.json) else value }).use { engine ->
            val request = number(engine)
            engine.device.current().journal.add(ReversibleAct("act", true, emptyList(),
                listOf(JournaledRow("probe", "rack", Json.Null, Json.objectOf("run" to Json.of("run00001"))))))
            engine.onPushResponse(request, response(request, write = true), timing)
            assertEquals(Json.objectOf("run" to Json.of("run00002")), engine.read(scope) { it.device("rack") })
            assertEquals(listOf(Json.objectOf("product" to Json.of("probe"), "key" to Json.of("rack"), "before" to Json.Null, "written" to Json.objectOf("run" to Json.of("run00002")))),
                engine.device.current().journal.single().local.map { it.json })
        }
    }

    // A start of `run00001` committed with `rows`, the act journaling those keyed by it, then answered as joined to `run00002`: the rows and
    // the journal it leaves.
    private fun joined(rows: Map<String, Json>, rename: DeviceKeyRename, merge: DeviceRowMerge = { _, _, kept, _ -> kept }) =
        engine(rename = rename, merge = merge).use { engine ->
            engine.commit(scope, Gesture(emptyList(), command = Command("probe.start", Json.objectOf(
                "id" to Json.of("run00001"), "startedAt" to Json.of(5_000), "join" to Json.of(true))),
                predict = listOf(Change.create("run", NewID.Given(RecordID("run00001")), mapOf("label" to Json.of("Run")))),
                local = rows.map { (key, value) -> DeviceWrite(key, value) }))
            val request = engine.nextPush()!!
            engine.device.current().journal.add(ReversibleAct("act", true, emptyList(),
                rows.filterKeys { it.startsWith("picture:run00001") }.map { (key, value) -> JournaledRow("probe", key, Json.Null, value) }))
            engine.onPushResponse(request, response(request, write = true), timing)
            engine.device.current().device["probe"] to engine.device.current().journal.single().local.map { it.json }
        }
    private val lap = { n: Int -> Json.objectOf("lap" to Json.of(n)) }

    // A join moves the rows keyed by the id it mapped to the key the product's hook answers, or drops them where it answers none; of two rows
    // moving to one key the first by key takes it, a row already under a key one moves to stays, every other row keeps its key, and the
    // journal follows each moved row and loses the rows that went.
    @Test fun writeMapMovesTheRowsKeyedByTheIdItMappedThroughTheProductHook() {
        val rename: DeviceKeyRename = { _, key, type, from, to ->
            val (mine, theirs) = from.json.str() to to.json.str()
            when {
                type != "run" -> key
                key == "picture:$mine" || key == "picture:$mine-a" -> "picture:$theirs"
                key == "picture:$mine-b" -> null
                key == "picture:$mine-c" -> "picture:$theirs-c"
                else -> key
            }
        }
        val (rows, journal) = joined(mapOf("picture:run00001" to lap(2), "picture:run00001-a" to lap(3), "picture:run00001-b" to lap(4),
            "picture:run00001-c" to lap(5), "picture:run00002-c" to lap(1), "picture:other001" to lap(9)), rename)
        assertEquals(mapOf("picture:run00002" to lap(2), "picture:run00002-c" to lap(1), "picture:other001" to lap(9)), rows?.obj())
        assertEquals(listOf(Json.objectOf("product" to Json.of("probe"), "key" to Json.of("picture:run00002"), "before" to Json.Null, "written" to lap(2))),
            journal)
    }

    // A row moved onto a key a row holds becomes what the product's merge hook answers, and its journaled rows go with it.
    @Test fun writeMapMergesARowMovedOntoAKeyARowHoldsThroughTheProductHook() {
        val (rows, journal) = joined(mapOf("picture:run00001" to lap(2), "picture:run00002" to lap(1)),
            rename = { _, key, _, from, to -> if (key == "picture:${from.json.str()}") "picture:${to.json.str()}" else key },
            merge = { _, _, kept, moved -> Json.objectOf("laps" to Json.array(kept.member("lap"), moved.member("lap"))) })
        assertEquals(mapOf("picture:run00002" to Json.objectOf("laps" to Json.array(Json.of(1), Json.of(2)))), rows?.obj())
        assertEquals(emptyList<Json>(), journal)
    }

    // A key the product declares no row for is the hook's own failure: the result rolls back and reports as `hook`.
    @Test fun writeMapRefusesAKeyTheProductDeclaresNoRowForAsTheHooksFailure() {
        val events = LinkedBlockingQueue<EngineEvent>()
        engine(rename = { _, key, _, _, _ -> if (key == "rack") "nowhere" else key }, telemetry = EngineTelemetry { events.add(it) }).use { engine ->
            val request = number(engine)
            val before = engine.snapshot()
            val failure = assertThrows(ProductHookFailure::class.java) { engine.onPushResponse(request, response(request, write = true), timing) }
            assertEquals(CommitFailure.Kind.malformed, (failure.cause as CommitFailure).kind)
            assertEquals(before, engine.snapshot())
            val reported = generateSequence { events.poll(2, TimeUnit.SECONDS) }.first { it.outcome != EngineOutcome.success }
            assertEquals(EngineEvent(EngineOperation.hook, EngineOutcome.failure), reported)
        }
    }

    // §7.4: a product hook's throw rolls the result back and reports as `hook`, never as the push's failure.
    @Test fun throwingDeviceRewriteRollsBackPredictionVerdictAndIntentResultWritesAndReportsHook() {
        val failure = IllegalStateException("private device contents")
        val events = LinkedBlockingQueue<EngineEvent>()
        engine(writes = { _, _, _, _, _ -> listOf(DeviceWrite("rack", Json.of("changed"))) }, rewrite = { _, _, _, _, _, _ -> throw failure },
            telemetry = EngineTelemetry { events.add(it) }).use { engine ->
            val request = number(engine)
            val before = engine.snapshot()
            assertSame(failure, assertThrows(ProductHookFailure::class.java) { engine.onPushResponse(request, response(request, write = true), timing) }.cause)
            assertEquals(before, engine.snapshot())
            assertEquals("sent", engine.device.current().entries().single().state)
            val reported = generateSequence { events.poll(2, TimeUnit.SECONDS) }.first { it.outcome != EngineOutcome.success }
            assertEquals(EngineEvent(EngineOperation.hook, EngineOutcome.failure), reported)
        }
    }

    @Test fun pendingDeviceWorkCountsOnlyDistinctKeysWhoseRowsStillExist() {
        engine().use { engine ->
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf("pending" to Json.of(true))))))
            val question = engine.signOut(pendingDeviceWork = { product, rows ->
                assertEquals("probe", product)
                assertEquals(mapOf("rack" to Json.objectOf("pending" to Json.of(true))), rows)
                listOf("rack", "rack", "missing")
            })
            assertFalse(question.member("complete").bool())
            assertEquals(1L, question.member("pending").long())
            assertEquals(1L, question.member("unsent").long())
            assertEquals(listOf("device:probe:rack:${Sha256.hex(Json.objectOf("pending" to Json.of(true)).jcs.encodeToByteArray())}"),
                question.member("counted").arr().map(Json::str))
        }
    }

    private fun anonymousPending() = Engine.memory(registry,
        clock = object : EngineClock { override fun now() = 5_000L }, actor = "r_aaaaaaaaaaaa",
        deviceHooks = DeviceHooks(pendingWork = { _, rows -> rows.keys.toList() + "missing" })).also {
        it.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf("pending" to Json.of(true))))))
    }

    @Test fun deviceOnlyAnonymousWorkRequiresPinnedAddAndSurvivesKeepAndReopen() {
        anonymousPending().use { engine ->
            val source = engine.activeReplica()
            val question = engine.signIn("A", mapOf("probe" to true))
            assertFalse(question.member("complete").bool())
            assertEquals(source, engine.activeReplica())
            assertEquals(Json.objectOf("pending" to Json.of(1)), question.member("due").arr().single().member("count"))
            val counted = question.member("due").arr().single().member("counted").arr().map(Json::str)
            assertTrue(engine.signIn("A", mapOf("probe" to true), mapOf("probe" to "add"), mapOf("probe" to counted)).flag("complete"))
            assertEquals(source, engine.activeReplica())
            assertEquals(Json.objectOf("pending" to Json.of(true)), engine.read(scope) { it.device("rack") })
            assertTrue(engine.signOut("keep").flag("complete"))
            Engine.memory(registry, engine.snapshot(), deviceHooks = DeviceHooks(pendingWork = { _, rows -> rows.keys.toList() })).use { reopened ->
                assertTrue(reopened.signIn("A", mapOf("probe" to true)).flag("complete"))
                assertEquals(Json.objectOf("pending" to Json.of(true)), reopened.read(scope) { it.device("rack") })
            }
        }
    }

    @Test fun changedDeviceOnlyWorkCannotBeDiscardedByAnEarlierAnswer() {
        anonymousPending().use { engine ->
            val question = engine.signIn("A", mapOf("probe" to true))
            val counted = question.member("due").arr().single().member("counted").arr().map(Json::str)
            val corrected = Json.objectOf("pending" to Json.of(true), "revision" to Json.of(2))
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", corrected))))
            assertFalse(engine.signIn("A", mapOf("probe" to true), mapOf("probe" to "discard"), mapOf("probe" to counted)).flag("complete"))
            assertEquals(corrected, engine.read(scope) { it.device("rack") })
            val current = engine.signIn("A", mapOf("probe" to true)).member("due").arr().single().member("counted").arr().map(Json::str)
            assertTrue(engine.signIn("A", mapOf("probe" to true), mapOf("probe" to "discard"), mapOf("probe" to current)).flag("complete"))
            assertNull(engine.read(scope) { it.device("rack") })
        }
    }

    @Test fun deviceOnlyWorkAddsToEmptyOrDormantAccountsWithoutBeingLost() {
        anonymousPending().use { engine ->
            assertTrue(engine.signIn("A", mapOf("probe" to false)).flag("complete"))
            assertEquals(Json.objectOf("pending" to Json.of(true)), engine.read(scope) { it.device("rack") })
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", null))))
            engine.signOut("keep")
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.of("new")))))
            val question = engine.signIn("A", mapOf("probe" to true))
            val counted = question.member("due").arr().single().member("counted").arr().map(Json::str)
            assertTrue(engine.signIn("A", mapOf("probe" to true), mapOf("probe" to "add"), mapOf("probe" to counted)).flag("complete"))
            assertEquals(Json.of("new"), engine.read(scope) { it.device("rack") })
        }
    }

    @Test fun pendingJournalCountsItsRecordsAndRejectsMalformedCounts() {
        anonymousPending().use { engine ->
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf(
                "count" to Json.objectOf("run" to Json.of(2), "lap" to Json.of(7)))))))
            val question = engine.signIn("A", mapOf("probe" to true))
            assertEquals(Json.objectOf("run" to Json.of(2), "lap" to Json.of(7)), question.member("due").arr().single().member("count"))
            engine.commit(scope, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf(
                "count" to Json.objectOf("run" to Json.of(-1)))))))
            val before = engine.snapshot()
            assertThrows(IllegalArgumentException::class.java) { engine.signIn("A", mapOf("probe" to true)) }
            assertEquals(before, engine.snapshot())
        }
    }

    @Test fun failedAddRollsBackSelectionAndRetainsDeviceOnlySource() {
        anonymousPending().use { engine ->
            val before = engine.snapshot()
            (engine.store as MemoryStore).failNextCommit = true
            assertEquals(CommitFailure.Kind.storeFailure,
                assertThrows(CommitFailure::class.java) { engine.signIn("A", mapOf("probe" to false)) }.kind)
            assertEquals(before, engine.snapshot())
            assertTrue(engine.signIn("A", mapOf("probe" to false)).flag("complete"))
            assertEquals(Json.objectOf("pending" to Json.of(true)), engine.read(scope) { it.device("rack") })
        }
    }
}
