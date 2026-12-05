package works.windmill.gym.store

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.gym.spelled
import works.windmill.domain.kit.FixedZone
import works.windmill.domain.kit.Id
import works.windmill.domain.kit.Instant
import works.windmill.domain.kit.Moment
import works.windmill.domain.kit.PlanError
import works.windmill.domain.kit.Reader
import works.windmill.gym.domain.sync.Exercise as DomainExercise
import works.windmill.gym.domain.sync.ProposeWorkout
import works.windmill.gym.domain.sync.Proposed
import works.windmill.gym.domain.sync.RoutineEntry
import works.windmill.gym.domain.sync.Session as DomainSession
import works.windmill.gym.domain.sync.SetTarget as DomainTarget
import works.windmill.gym.domain.sync.WorkoutProposal
import works.windmill.gym.presentation.*
import works.windmill.platform.i18n.text
import works.windmill.platform.telemetry.Telemetry
import works.windmill.sync.api.Change
import works.windmill.sync.api.CommitFailure
import works.windmill.sync.api.DeviceWrite
import works.windmill.sync.api.Gesture
import works.windmill.sync.api.NewID
import works.windmill.sync.core.ClockReading
import works.windmill.sync.core.Command
import works.windmill.sync.core.Json
import works.windmill.sync.core.RecordID
import works.windmill.sync.core.Registry
import works.windmill.sync.engine.*
import works.windmill.sync.modelserver.*
import works.windmill.sync.schema.Gym
import works.windmill.sync.schema.SyncSchema

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class WorkoutImportsTests {
    @get:Rule val tmp = TemporaryFolder()
    private val scope = WorkoutImports.scope
    private var testNow = 100_000L
    private val timing get() = RequestTiming(ClockReading(testNow, testNow, "boot"), ClockReading(testNow, testNow, "boot"))
    private fun engine(snapshot: Json? = null, pushMaxBytes: Int? = null) = if (pushMaxBytes == null) Engine.memory(SyncSchema.registry, snapshot,
        clock = object : EngineClock { override fun now() = testNow },
        deviceHooks = EngineTraining.deviceHooks)
        else Engine.memory(SyncSchema.registry, snapshot, clock = object : EngineClock { override fun now() = testNow }, pushMaxBytes = pushMaxBytes,
        deviceHooks = EngineTraining.deviceHooks)
    private fun finished(id: String = "session01", start: Long = 1_000, finish: Long = 3_000) =
        SavedWorkout(Session(id, start, finish), listOf(TrainingSet("set00001", "back-squat", weightKg = 60.0,
            reps = 5, completedAtMs = 2_000)), deleted = listOf("deleted01"))
    private fun outbox(engine: Engine): List<Json> = engine.snapshot().member("replicas").arr().flatMap { it["outbox"]?.arr().orEmpty() }
    private fun sources(engine: Engine) = engine.read(scope) { reader -> reader.devices(WorkoutImports.journalPrefix).values
        .flatMap { it.member("items").obj().values } }

    @Test fun aGestureBuildFailureAbortsPreparationWithoutARefusalOrJournalWrite() {
        val definition = SyncSchema.registry.json
        val commands = definition.member("commands").arr().map { command ->
            if (command["name"] != Json.of("gym.importSession")) command
            else Json.Obj((command.obj() + ("predicts" to Json.array())).toList())
        }
        val registry = Registry(Json.Obj((definition.obj() + ("commands" to Json.Arr(commands))).toList()))
        Engine.memory(registry, clock = object : EngineClock { override fun now() = testNow }).use { local ->
            val imports = WorkoutImports(local)
            val before = local.snapshot()
            assertThrows(PlanError::class.java) { imports.prepare(finished()) }
            assertEquals(before, local.snapshot())
            assertEquals(emptyList<Json>(), sources(local))
            assertEquals(emptyList<ImportRefusal>(), imports.refusals())
        }
    }

    @Test fun aDeferredAdoptionPreservesAnExistingJournalAndRetriesWithoutASecondSourceCount() {
        val original = engine().use { local ->
            WorkoutImports(local).prepare(finished(start = 101_000, finish = 103_000))
            local.snapshot()
        }
        val definition = SyncSchema.registry.json
        val commands = definition.member("commands").arr().map { command ->
            if (command["name"] != Json.of("gym.importSession")) command
            else Json.Obj((command.obj() + ("predicts" to Json.array())).toList())
        }
        val registry = Registry(Json.Obj((definition.obj() + ("commands" to Json.Arr(commands))).toList()))
        val held = Engine.memory(registry, original, clock = object : EngineClock { override fun now() = testNow },
            deviceHooks = EngineTraining.deviceHooks).use { local ->
            val imports = WorkoutImports(local)
            val opening = imports.opening("session01")
            val before = sources(local).map(Json::jcs)
            assertTrue(imports.prepareForAdoption(finished()) is PlanError)
            val deferred = local.snapshot()
            val stale = assertThrows(TrainingRefused::class.java) { imports.discardRefusal("session01", opening) }
            assertEquals("saved-workout-changed", stale.code)
            assertEquals(deferred, local.snapshot())
            engine(deferred).use { retried ->
                val retry = WorkoutImports(retried)
                assertNull(retry.prepareForAdoption(finished(start = 101_000, finish = 103_000)))
                assertEquals(finished(), retry.retainedWorkouts().single())
                assertEquals(emptyMap<String, Json>(), retried.read(scope) { it.devices("rack:deferredImport") })
            }
            assertEquals(before, sources(local).map(Json::jcs))
            assertEquals(emptyList<Json>(), outbox(local))
            assertEquals(Json.objectOf("session" to Json.of(1), "set" to Json.of(2)), local.anonCount(local.activeReplica(), "gym"))
            val server = EngineRoomFixture.server()
            signIn(local, server)
            pull(local, server)
            assertTrue(WorkoutImports(local).reconcileConfirmed() is PlanError)
            assertEquals(before, sources(local).map(Json::jcs))
            assertEquals(emptyList<ImportDeletion>(), WorkoutImports(local).deletedSets())
            assertEquals(emptyList<Json>(), outbox(local))
            local.snapshot()
        }
        engine(held).use { local ->
            val imports = WorkoutImports(local)
            assertNull(imports.reconcileConfirmed())
            assertEquals(emptyMap<String, Json>(), local.read(scope) { it.devices("rack:deferredImport") })
            assertEquals(listOf("gym.importSession"), outbox(local).map { it.member("intent").member("cmd").member("name").str() })
            assertEquals(finished(), imports.retainedWorkouts().single())
        }
    }

    @Test fun deferringAFinishedCopyOfAQueuedStartCountsItsPendingSetsOnlyOnce() {
        val row = finished().copy(deleted = emptyList())
        val original = engine().use { local ->
            WorkoutImports(local).prepare(row.copy(session = row.session.copy(finishedAtMs = null)))
            assertEquals("queued", sources(local).single { it["kind"] == Json.of("start") }.member("state").str())
            local.snapshot()
        }
        val definition = SyncSchema.registry.json
        val commands = definition.member("commands").arr().map { command ->
            if (command["name"] != Json.of("gym.importSession")) command
            else Json.Obj((command.obj() + ("predicts" to Json.array())).toList())
        }
        val registry = Registry(Json.Obj((definition.obj() + ("commands" to Json.Arr(commands))).toList()))
        Engine.memory(registry, original, clock = object : EngineClock { override fun now() = testNow },
            deviceHooks = DeviceHooks(pendingWork = WorkoutImports.pendingDeviceWork)).use { local ->
            val imports = WorkoutImports(local)
            val before = sources(local).map(Json::jcs)
            assertTrue(imports.prepareForAdoption(row) is PlanError)
            assertEquals(before, sources(local).map(Json::jcs))
            assertEquals(emptyList<Json>(), outbox(local))
            assertEquals(Json.objectOf("session" to Json.of(1), "set" to Json.of(1)), local.anonCount(local.activeReplica(), "gym"))
            assertEquals(Json.objectOf("session" to Json.of(1)), local.read(scope) {
                it.devices("rack:deferredImport").values.single().member("count")
            })
        }
    }

    @Test fun discardingADeferredSourceRemovesItsRetryMarkerInTheSameCommit() {
        val definition = SyncSchema.registry.json
        val commands = definition.member("commands").arr().map { command ->
            if (command["name"] != Json.of("gym.importSession")) command
            else Json.Obj((command.obj() + ("predicts" to Json.array())).toList())
        }
        val registry = Registry(Json.Obj((definition.obj() + ("commands" to Json.Arr(commands))).toList()))
        Engine.memory(registry, clock = object : EngineClock { override fun now() = testNow },
            deviceHooks = DeviceHooks(pendingWork = WorkoutImports.pendingDeviceWork)).use { local ->
            val imports = WorkoutImports(local)
            assertTrue(imports.prepareForAdoption(finished()) is PlanError)
            val source = sources(local).single().member("source").jcs
            imports.discardRefusal("session01")
            assertEquals(emptyMap<String, Json>(), local.read(scope) { it.devices("rack:deferredImport") })
            assertEquals(source, sources(local).single().member("source").jcs)
            assertEquals("discarded", sources(local).single().member("state").str())
            assertEquals(emptyList<Json>(), outbox(local))
            assertEquals(Json.objectOf(), local.anonCount(local.activeReplica(), "gym"))
        }
    }

    @Test fun aNegativeStartRetainsTheDomainsSpecificBadInstantRefusal() {
        engine().use { local ->
            val imports = WorkoutImports(local)
            val row = finished(start = -1)
            imports.prepare(row)
            assertEquals(listOf(ImportRefusal(row.session.id, row.session, row.sets, row.deleted,
                "bad-instant", WorkoutImports.reasonFor("bad-instant"))), imports.refusals())
            assertEquals(listOf("refused"), sources(local).map { it.member("state").str() })
            assertEquals(row, diskJson.decodeFromString(SavedWorkout.serializer(), sources(local).single().member("source").jcs))
            assertEquals(emptyList<Json>(), outbox(local))
        }
    }

    @Test fun aLoadThatWouldBeRoundedKeepsItsExactSourceAndRequiresCorrection() {
        engine().use { local ->
            val imports = WorkoutImports(local)
            val row = finished().let { it.copy(sets = listOf(it.sets.single().copy(weightKg = 60.001))) }
            imports.prepare(row)
            assertEquals(listOf(ImportRefusal(row.session.id, row.session, row.sets, row.deleted,
                "source-needs-correction", WorkoutImports.reasonFor("source-needs-correction"))), imports.refusals())
            assertEquals(listOf("refused"), sources(local).map { it.member("state").str() })
            assertEquals(row, diskJson.decodeFromString(SavedWorkout.serializer(), sources(local).single().member("source").jcs))
            assertEquals(emptyList<Json>(), outbox(local))
        }
    }

    @Test fun aCorruptStartEntryMakesTheWholeSourceUnreadableWithoutChangingItsBytes() = runBlocking {
        for (state in listOf("refused", "pending", "retained", "queued", "submitted")) engine().use { local ->
            val imports = WorkoutImports(local)
            val row = finished(start = 101_000, finish = 103_000).let { it.copy(session = it.session.copy(finishedAtMs = null),
                sets = listOf(it.sets.single().copy(completedAtMs = 102_000), it.sets.single().copy(id = "set00002", completedAtMs = 102_001)), deleted = emptyList()) }
            imports.prepare(row)
            local.commit(scope) { context ->
                val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                    val items = journal.member("items").obj().mapValues { (_, item) ->
                        if (item["kind"] != Json.of("start")) item else {
                            val source = item.member("source")
                            val entries = source.member("entries").obj().mapValues { (id, entry) ->
                                if (id != "set00002") entry else Json.Obj((entry.obj() + ("set" to
                                    Json.Obj((entry.member("set").obj() + ("reps" to Json.of("eight"))).toList()))).toList())
                            }
                            Json.Obj((item.obj() + mapOf("state" to Json.of(state), "source" to
                                Json.Obj((source.obj() + ("entries" to Json.Obj(entries.toList()))).toList()))).toList())
                        }
                    }
                    DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                }
                Gesture(emptyList(), local = writes) to Unit
            }
            val before = local.snapshot()
            val raw = sources(local).single { it["kind"] == Json.of("start") }.member("source").jcs
            val failure = ImportRefusal(row.session.id, null, emptyList(), emptyList(), "source-unreadable",
                WorkoutImports.reasonFor("source-unreadable"), "start")
            assertEquals(if (state == "refused") listOf(failure) else emptyList<ImportRefusal>(), imports.refusals())
            assertEquals(emptyList<SavedWorkout>(), imports.retainedWorkouts())
            assertEquals(emptyList<SavedWorkout>(), imports.startSources())
            val review = imports.reviewWorkouts().single { it.id == row.session.id }
            assertNull(review.workout)
            assertFalse(review.adding)
            assertEquals(listOf(failure), review.refusals)
            assertEquals(raw, sources(local).single { it["kind"] == Json.of("start") }.member("source").jcs)
            assertEquals(before, local.snapshot())
            if (state == "refused") EngineRoomFixture(tmp.newFolder(), this, snapshot = before).use { room ->
                assertEquals(emptyList<SessionSummary>(), room.store.history.refusedImports())
                assertNull(room.store.history.shelfDetail(row.session.id))
            }
        }
    }

    @Test fun anUnreadableQueuedStartDoesNotBlockAnotherItemsReconciliation() {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val imports = WorkoutImports(local)
            val saved = finished(id = "broken001").let { it.copy(session = it.session.copy(finishedAtMs = null)) }
            imports.prepare(saved)
            signIn(local, server)
            pull(local, server)
            local.commit(scope) { context ->
                val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                    val items = journal.member("items").obj().mapValues { (_, item) ->
                        when (item["kind"]) {
                            Json.of("start") -> Json.Obj((item.obj() + ("source" to
                                Json.Obj((item.member("source").obj() + ("session" to Json.of("unreadable"))).toList()))).toList())
                            Json.of("operation") -> Json.Obj((item.obj() + mapOf("state" to Json.of("recovering"),
                                "recoveryGestures" to Json.array())).toList())
                            else -> item
                        }
                    }
                    DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                }
                Gesture(emptyList(), local = writes) to Unit
            }
            val broken = sources(local).single { it["kind"] == Json.of("start") }.jcs
            val operationSource = sources(local).single { it["kind"] == Json.of("operation") }.member("source").jcs
            imports.reconcileConfirmed()
            assertEquals(broken, sources(local).single { it["kind"] == Json.of("start") }.jcs)
            assertEquals(operationSource, sources(local).single { it["kind"] == Json.of("operation") }.member("source").jcs)
            assertEquals(listOf(ImportRefusal("set00001", null, saved.sets, emptyList(), "recovery-retry",
                WorkoutImports.reasonFor("recovery-retry"), "operation", "broken001")), imports.refusals())
            val review = imports.reviewWorkouts().single { it.id == "broken001" }
            assertFalse(review.adding)
            assertNull(review.workout)
            assertEquals(imports.refusals() + ImportRefusal("broken001", null, emptyList(), emptyList(), "source-unreadable",
                WorkoutImports.reasonFor("source-unreadable"), "start"), review.refusals)
        }
    }

    @Test fun anUnreadableOperationParentDoesNotBlockReadsReconciliationOrAnotherWritesReceipt() = runBlocking {
        for (state in listOf("pending", "recovering", "resolved")) {
            val server = EngineRoomFixture.server()
            engine(stranded(server)).use { local ->
                local.commit(scope) { context ->
                    val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                        val items = journal.member("items").obj().mapValues { (_, item) ->
                            if (item["kind"] != Json.of("operation")) item else Json.Obj((item.obj() - "submissionGesture" +
                                mapOf("source" to Json.Obj((item.member("source").obj() + ("sessionId" to Json.of(42))).toList()), "state" to Json.of(state))).toList())
                        }
                        DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                    }
                    Gesture(emptyList(), local = writes) to Unit
                }
                val imports = WorkoutImports(local)
                val broken = sources(local).single { it["kind"] == Json.of("operation") }.jcs
                assertEquals(emptyList<ImportOperation>(), imports.operations())
                assertEquals("set00001", imports.opening("set00001").id)
                if (state != "resolved") assertEquals(listOf(ImportRefusal("set00001", null, emptyList(), emptyList(),
                    "source-unreadable", WorkoutImports.reasonFor("source-unreadable"), "operation")),
                    imports.reviewWorkouts().single { it.id == "set00001" }.refusals)
                EngineTraining(local).startSession(SessionStart("other001", 5_000))
                push(local, server)
                assertNull(imports.reconcileConfirmed())
                assertEquals(broken, sources(local).single { it["kind"] == Json.of("operation") }.jcs)
                assertEquals(emptyList<Json>(), outbox(local))
                assertEquals("other001", EngineTraining(local).openWorkout()?.session?.id)
            }
        }
    }

    @Test fun recoveryPreviewWritesNothingAndCorrectionPreservesTheRawLegacySet() {
        val row = finished(start = 101_000, finish = 103_000).copy(sets = listOf(finished().sets.single().copy(completedAtMs = 102_000)))
        engine().use { local ->
            val imports = WorkoutImports(local)
            imports.prepare(row)
            local.commit(scope) { context ->
                val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                    val items = journal.member("items").obj().mapValues { (_, item) ->
                        val source = item.member("source")
                        val sets = source.member("sets").arr().map { set -> Json.Obj((set.obj() + ("kind" to Json.of("warmup")) + ("rpe" to Json.of(8.5))).toList()) }
                        Json.Obj((item.obj() + ("source" to Json.Obj((source.obj() + ("sets" to Json.Arr(sets))).toList()))).toList())
                    }
                    DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                }
                Gesture(emptyList(), local = writes) to Unit
            }
            val original = sources(local).single().member("source")
            val opening = imports.opening(row.session.id)
            val before = local.snapshot()
            assertEquals("bad-instant", imports.preview(opening, row, false, testNow))
            assertEquals(before, local.snapshot())
            val corrected = finished()
            assertNull(imports.preview(opening, corrected, false, testNow))
            assertEquals(before, local.snapshot())
            imports.replaceAndRetry(row.session.id, corrected, opening = opening)
            val saved = sources(local).single()
            assertEquals(original, saved.member("original"))
            val legacy = saved.member("source").member("sets").arr().single()
            assertEquals(listOf(Json.of("warmup"), Json.of(8.5)), listOf(legacy["kind"], legacy["rpe"]))
            assertEquals(listOf("session01"), outbox(local).map { it.member("intent").member("cmd").member("args").member("id").str() })
            val sent = outbox(local).single().member("intent").member("cmd").member("args").member("sets").arr().single()
            assertEquals(listOf(null, null), listOf(sent["kind"], sent["rpe"]))
            engine(local.snapshot()).use { reopened -> assertEquals(corrected, WorkoutImports(reopened).retainedWorkouts().single()) }
        }
    }

    @Test fun aFixThatMovesABarbellLoadBelowZeroIsRefusedWhileTheLoadTheWorkoutRecordedStands() {
        val recorded = finished().sets.single().copy(weightKg = -10.0)
        val row = finished(start = 101_000, finish = 103_000).copy(sets = listOf(recorded.copy(completedAtMs = 102_000)))
        engine().use { local ->
            val imports = WorkoutImports(local)
            imports.prepare(row)
            val opening = imports.opening(row.session.id)
            val kept = finished().copy(sets = listOf(recorded))
            val moved = finished().copy(sets = listOf(recorded.copy(weightKg = -5.0)))
            val before = local.snapshot()
            assertNull(imports.preview(opening, kept, false, testNow))
            assertEquals("invalid-set", imports.preview(opening, moved, false, testNow))
            assertEquals(before, local.snapshot())
            imports.replaceAndRetry(row.session.id, moved, opening = opening)
            assertEquals(listOf("refused" to "invalid-set"), sources(local).map { it.member("state").str() to it.member("code").str() })
            assertTrue(outbox(local).isEmpty())
            imports.replaceAndRetry(row.session.id, kept, opening = imports.opening(row.session.id))
            assertEquals(listOf(-10.0), outbox(local).single().member("intent").member("cmd").member("args").member("sets").arr()
                .map { it.member("weightKg").num() })
        }
    }

    @Test fun anOpenCorrectionUpdatesItsOwedChildInTheSameGuardedGesture() {
        val row = finished(start = 101_000, finish = 103_000).let { it.copy(session = it.session.copy(finishedAtMs = null),
            sets = it.sets.map { set -> set.copy(completedAtMs = 102_000, note = "Retained") }, deleted = emptyList()) }
        engine().use { local ->
            val imports = WorkoutImports(local)
            imports.prepare(row)
            val opening = imports.opening(row.session.id)
            val corrected = row.copy(session = row.session.copy(startedAtMs = 1_000), sets = row.sets.map { it.copy(weightKg = 81.25, completedAtMs = 2_000) })
            assertNull(imports.preview(opening, corrected, false, testNow))
            imports.replaceOpenAndRetry(row.session.id, corrected, opening) { true }
            val items = sources(local)
            val start = items.single { it["kind"] == Json.of("start") }
            val child = items.single { it["kind"] == Json.of("operation") }
            assertEquals(start.member("source").member("entries").member("set00001"), child.member("source"))
            assertEquals(corrected.sets.single(), diskJson.decodeFromString(OwedSet.serializer(), child.member("source").jcs).set)
            assertEquals(Json.of("Append"), child.member("source")["write"])
            assertEquals(Json.of("pending"), child["state"])
            assertEquals(Json.Null, outbox(local).single().member("intent").member("cmd").member("args")["finishedAt"] ?: Json.Null)
        }
    }

    @Test fun markFinishedKeepsTheEditedOpenCopyAndResolvesOnlyItsOwnOwedChildren() {
        val row = finished(start = 101_000, finish = 103_000).let { it.copy(session = it.session.copy(finishedAtMs = null),
            sets = it.sets.map { set -> set.copy(completedAtMs = 102_000, note = "Retained") }, deleted = emptyList()) }
        engine().use { local ->
            val imports = WorkoutImports(local)
            imports.prepare(row)
            val original = sources(local).single { it["kind"] == Json.of("start") }.member("source")
            val corrected = row.copy(session = row.session.copy(startedAtMs = 1_000, finishedAtMs = 3_000),
                sets = row.sets.map { it.copy(weightKg = 81.25, completedAtMs = 2_000) })
            val opening = imports.opening(row.session.id)
            assertNull(imports.preview(opening, corrected, true, testNow))
            imports.keepWorkout(row.session.id, opening, { true }, corrected)
            val items = sources(local)
            assertEquals(original, items.single { it["kind"] == Json.of("finished") }.member("original"))
            assertEquals(corrected, imports.retainedWorkouts().single())
            assertTrue(items.filter { it["kind"] in setOf(Json.of("start"), Json.of("operation")) }.all { it["state"] == Json.of("resolved") })
            assertEquals(1, outbox(local).size)
            assertEquals("gym.importSession", outbox(local).single().member("intent").member("cmd").member("name").str())
        }
    }

    @Test fun staleRecoveryOpeningsAndOwnerChangesRefuseWithoutAnyJournalWrite() {
        engine().use { local ->
            val imports = WorkoutImports(local)
            val row = finished(start = 101_000, finish = 103_000)
            imports.prepare(row)
            val opening = imports.opening(row.session.id)
            val before = local.snapshot()
            assertEquals("account-changed", assertThrows(TrainingRefused::class.java) { imports.discardRefusal(row.session.id, opening) { false } }.code)
            assertEquals(before, local.snapshot())
            imports.replaceAndRetry(row.session.id, row.copy(sets = row.sets.map { it.copy(note = "A correction") }), opening = opening)
            val changed = local.snapshot()
            assertEquals("saved-workout-changed", assertThrows(TrainingRefused::class.java) { imports.discardRefusal(row.session.id, opening) }.code)
            assertEquals(changed, local.snapshot())
            val fresh = imports.opening(row.session.id)
            local.signIn("A", mapOf("gym" to false))
            val otherReplica = local.snapshot()
            assertEquals("account-changed", assertThrows(TrainingRefused::class.java) { imports.discardRefusal(row.session.id, fresh) }.code)
            assertEquals(otherReplica, local.snapshot())
        }
    }

    @Test fun refusedOperationRecoveryChecksTheOpeningAndOwnerBeforeSchedulingAndRetainsFailure() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server)).use { local ->
            val imports = WorkoutImports(local)
            val opening = imports.opening("set00001")
            val before = local.snapshot()
            assertEquals("account-changed", assertThrows(TrainingRefused::class.java) { imports.retryOperation(opening) { false } }.code)
            assertEquals(before, local.snapshot())
            local.failNextCommit()
            assertThrows(CommitFailure::class.java) { imports.retryOperation(opening) { true } }
            assertEquals(before, local.snapshot())
            assertEquals(setOf("set00001"), imports.retainedOperationSetIds())
            val original = sources(local).single { it["kind"] == Json.of("operation") }.member("source")
            imports.retryOperation(opening) { true }
            assertEquals(original, sources(local).single { it["kind"] == Json.of("operation") }.member("source"))
            assertEquals("gym.correctSession", outbox(local).single().member("intent").member("cmd").member("name").str())
            val adding = imports.reviewWorkouts().single()
            assertTrue(adding.adding); assertTrue(adding.operationsOnly)
            assertEquals(diskJson.decodeFromString(OwedSet.serializer(), original.jcs).set, adding.workout!!.sets.single())
            val scheduled = local.snapshot()
            assertEquals("saved-workout-changed", assertThrows(TrainingRefused::class.java) { imports.retryOperation(opening) { true } }.code)
            assertEquals(scheduled, local.snapshot())
        }
    }

    @Test fun discardedPhoneCopiesRejectStaleUiKeepWithoutSchedulingAndLegacyMissingKeepIsIdempotent() {
        engine().use { local ->
            val imports = WorkoutImports(local)
            val row = finished(start = 101_000, finish = 103_000).let { it.copy(session = it.session.copy(finishedAtMs = null), deleted = emptyList()) }
            imports.prepare(row)
            val opening = imports.opening(row.session.id)
            imports.discardRefusal(row.session.id, opening)
            val discarded = local.snapshot()
            assertEquals("saved-workout-changed", assertThrows(TrainingRefused::class.java) { imports.keepWorkout(row.session.id, opening) }.code)
            assertEquals(discarded, local.snapshot()); assertTrue(outbox(local).isEmpty())
            imports.keepWorkout(row.session.id)
            assertEquals(discarded, local.snapshot())
        }
    }

    @Test fun unreadableOperationParentsStayOpaqueAlongsideHealthyCopiesWithoutChangingSourceBytes() = runBlocking {
        for (parent in listOf(Json.Null, Json.of(17))) for (state in listOf("refused", "recovering")) {
            val healthy = engine().use { anonymous ->
                WorkoutImports(anonymous).prepare(finished("healthy01", 101_000, 103_000).copy(sets = listOf(finished().sets.single().copy(id = "healthyset", completedAtMs = 102_000))))
                anonymous.read(scope) { it.devices(WorkoutImports.journalPrefix).values.single() }
            }
            engine(stranded(EngineRoomFixture.server())).use { local ->
                val imports = WorkoutImports(local)
                local.commit(scope) { context ->
                    val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                        val items = journal.member("items").obj().mapValues { (_, item) ->
                            if (item["kind"] != Json.of("operation")) item else Json.Obj((item.obj() + mapOf(
                                "source" to Json.Obj((item.member("source").obj() + ("sessionId" to parent)).toList()), "state" to Json.of(state))).toList())
                        }
                        DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                    }
                    Gesture(emptyList(), local = writes + DeviceWrite(WorkoutImports.journalPrefix + "healthy", healthy)) to Unit
                }
                val before = local.snapshot()
                val raw = sources(local).single { it["kind"] == Json.of("operation") }.member("source").jcs
                val rows = imports.reviewWorkouts()
                assertEquals(setOf("healthy01", "set00001"), rows.map { it.id }.toSet())
                val opaque = rows.single { it.id == "set00001" }
                assertNull(opaque.workout); assertFalse(opaque.adding); assertTrue(opaque.operationsOnly)
                assertEquals(listOf("source-unreadable"), opaque.refusals.map { it.code })
                assertTrue(opaque.refusals.single().sets.isEmpty())
                assertNotNull(rows.single { it.id == "healthy01" }.workout)
                assertEquals(raw, sources(local).single { it["kind"] == Json.of("operation") }.member("source").jcs)
                assertEquals(before, local.snapshot())
            }
        }
    }

    @Test fun refusedOperationRetryUsesTheExistingV5FallbackWithoutChangingItsSource() = runBlocking {
        val server = EngineRoomFixture.oldServer()
        engine(stranded(server)).use { local ->
            val imports = WorkoutImports(local)
            val original = sources(local).single { it["kind"] == Json.of("operation") }.member("source")
            imports.retryOperation(imports.opening("set00001")) { true }
            assertEquals("gym.start", outbox(local).single().member("intent").member("cmd").member("name").str())
            assertEquals(original, sources(local).single { it["kind"] == Json.of("operation") }.member("source"))
            repeat(12) { push(local, server); pull(local, server); EngineTraining(local).reconcileImports() }
            assertTrue(imports.refusals().isEmpty())
            assertFalse(imports.hasOwedSets("session01"))
        }
    }

    @Test fun failedLocalCopyDiscardRetainsTheExactSourceAndCanBeRetried() {
        engine().use { local ->
            val imports = WorkoutImports(local)
            imports.prepare(finished(start = 101_000, finish = 103_000))
            val opening = imports.opening("session01")
            val before = local.snapshot()
            local.failNextCommit()
            assertThrows(CommitFailure::class.java) { imports.discardRefusal("session01", opening) }
            assertEquals(before, local.snapshot())
            val source = sources(local).single().member("source")
            imports.discardRefusal("session01", opening)
            assertEquals(source, sources(local).single().member("source"))
            assertEquals("discarded", sources(local).single().member("state").str())
            assertTrue(outbox(local).isEmpty())
        }
    }

    @Test fun aLateServerFinishRefusalKeepsTheAdoptedSetRecoverableAcrossRestart() = runBlocking {
        val server = EngineRoomFixture.server()
        lateinit var original: TrainingSet
        val snapshot = engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
            gym.fixSet("session01", "set00001", SetFix(note = "Original"))
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            original = gym.imports.operations().single().entry.set
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).finishSession("session01", 3_000); push(other, server)
            }
            gym.finishSession("session01", 4_000)
            push(local, server)
            local.snapshot()
        }
        engine(snapshot).use { reopened ->
            val gym = EngineTraining(reopened)
            gym.imports.retry(original.id)
            repeat(12) { gym.reconcileImports(); push(reopened, server); pull(reopened, server) }
            engine().use { account ->
                signIn(account, server); pull(account, server)
                val accepted = EngineTraining(account).details().flatMap { it.sets }
                assertEquals("A server refusal must not strand an accepted adopted set", 1, accepted.size)
                assertEquals(original, accepted.single().copy(id = original.id, setNumber = original.setNumber))
            }
            assertTrue(gym.imports.refusals().isEmpty())
            assertFalse(gym.imports.hasOwedSets("session01"))
        }
    }

    @Test fun recoveryAgainstAnAdvertisedV5ServerUsesAnAcceptedFallback() = runBlocking {
        val server = EngineRoomFixture.oldServer()
        engine(stranded(server)).use { local ->
            val hello = server.hello(Credential.Account("A"), 100_000)
            local.onHello(SyncResponse(hello.status, hello.body), timing)
            val gym = EngineTraining(local)
            val original = gym.imports.refusals().single().sets.single()
            val standing = gym.session("session01")!!.sets.single()
            gym.imports.retry(original.id)
            repeat(12) { gym.reconcileImports(); push(local, server); pull(local, server) }
            engine().use { account ->
                signIn(account, server); pull(account, server)
                val accepted = EngineTraining(account).details().flatMap { it.sets }
                assertEquals("Old servers must receive an accepted recovery, not unsupported correction arguments", 2, accepted.size)
                assertEquals(standing, accepted.single { it.id == standing.id })
                assertEquals(original, accepted.single { it.id != standing.id }.copy(id = original.id, setNumber = original.setNumber))
            }
            assertTrue(gym.imports.refusals().isEmpty())
            assertFalse(gym.imports.hasOwedSets("session01"))
        }
    }

    @Test fun lateRefusalsOfSeveralSetsRecoverWithoutStartingCompetingWorkouts() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            for (n in 1..3) gym.appendSet("session01", SetWrite("set0000$n", "back-squat", 60.0 + n, n,
                2_000L + n))
            val original = gym.session("session01")!!.sets
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).finishSession("session01", 3_000); push(other, server)
            }
            gym.finishSession("session01", 4_000); push(local, server)
            repeat(20) { gym.reconcileImports(); push(local, server); pull(local, server) }
            assertTrue(gym.imports.refusals().map { it.code }.toString(), gym.imports.refusals().isEmpty())
            assertFalse(gym.imports.hasOwedSets("session01"))
            val sets = gym.details().flatMap { it.sets }.sortedBy { it.completedAtMs }
            assertEquals(original, sets.mapIndexed { i, set -> set.copy(id = original[i].id, setNumber = original[i].setNumber) })
            assertTrue(gym.details().all { !it.session.isOpen })
        }
    }

    @Test fun anAlreadyPulledFinishBeforeTheSavedSetUsesASeparateWorkoutWithoutChangingItsTime() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
            gym.fixSet("session01", "set00001", SetFix(note = "Original"))
            val original = gym.session("session01")!!.sets.single()
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).finishSession("session01", 1_500); push(other, server)
            }
            pull(local, server)
            repeat(12) {
                gym.imports.refusals().forEach { gym.imports.retry(it.id) }
                gym.reconcileImports(); push(local, server); pull(local, server)
            }
            val accepted = gym.details().flatMap { it.sets }
            assertEquals("A confirmed remote finish must not trap a valid saved set in bad-instant retries", 1, accepted.size)
            assertEquals(original, accepted.single().copy(id = original.id, setNumber = original.setNumber))
            assertEquals(1_500L, gym.session("session01")!!.session.finishedAtMs)
            assertTrue(gym.details().all { !it.session.isOpen })
            assertFalse(gym.imports.hasOwedSets("session01"))
            assertTrue(gym.imports.refusals().isEmpty())
        }
    }

    @Test fun aCorrectionOverlapRefusalCanRetryThroughASeparateWorkout() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server)).use { local ->
            val gym = EngineTraining(local)
            val original = gym.imports.refusals().single().sets.single()
            val standing = gym.session("session01")!!.sets.single()
            engine().use { other ->
                signIn(other, server); pull(other, server)
                val remote = EngineTraining(other)
                remote.startSession(SessionStart("overlap01", 1_500)); push(other, server)
                remote.finishSession("overlap01", 2_900); push(other, server)
            }
            pull(local, server)
            gym.imports.retry(original.id)
            gym.reconcileImports(); push(local, server)
            assertEquals(1, gym.imports.refusals().size)
            repeat(12) {
                gym.imports.refusals().forEach { gym.imports.retry(it.id) }
                gym.reconcileImports(); push(local, server); pull(local, server)
            }
            val sets = gym.details().flatMap { it.sets }
            assertEquals("An overlapping workout must not strand the saved set", 2, sets.size)
            assertEquals(standing, sets.single { it.id == standing.id })
            assertEquals(original, sets.single { it.id != standing.id }.copy(id = original.id, setNumber = original.setNumber))
            assertTrue(gym.details().all { !it.session.isOpen })
            assertFalse(gym.imports.hasOwedSets("session01"))
            assertTrue(gym.imports.refusals().isEmpty())
        }
    }

    @Test fun anAutomaticCloseBeforeALaterAcceptedSetUsesASeparateWorkout() = runBlocking {
        testNow = 20_000_000
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, testNow - 1_000))
            val original = gym.session("session01")!!.sets.single()
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            assertEquals(Json.of("stale"), local.read(scope) { it.confirmed("session", RecordID("session01")) }!!.values["closedBy"])
            repeat(12) { gym.reconcileImports(); push(local, server); pull(local, server) }
            val accepted = gym.details().flatMap { it.sets }
            assertEquals(original, accepted.single().copy(id = original.id, setNumber = original.setNumber))
            assertEquals(1_000L, gym.session("session01")!!.session.finishedAtMs)
            assertTrue(gym.details().all { !it.session.isOpen })
            assertFalse(gym.imports.hasOwedSets("session01"))
            assertTrue(gym.imports.refusals().isEmpty())
        }
    }

    @Test fun anOwedBarbellSetBelowZeroThatAnOlderBuildRecordedStillSyncsAfterUpgrade() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            // An older build took this barbell load below zero offline; the floor guards only a load entered now.
            local.commit(scope, Gesture(listOf(Change.create("set",
                NewID.Given(RecordID("set00001")), mapOf("sessionId" to Json.of("session01"),
                    "exerciseId" to Json.of("back-squat"), "weightKg" to Json.of(-2.5), "reps" to Json.of(5), "completedAt" to Json.of(2_000))))))
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            assertEquals(-2.5, gym.imports.operations().single().entry.set.weightKg, 0.0)
            repeat(12) { gym.reconcileImports(); push(local, server); pull(local, server) }
            assertFalse(gym.imports.hasOwedSets("session01"))
            assertEquals(listOf("set00001" to -2.5), gym.details().flatMap { it.sets }.map { it.id to it.weightKg })
            assertTrue(gym.imports.refusals().isEmpty())
            assertTrue(local.notices("gym").notices.value.isEmpty())
            assertTrue(outbox(local).isEmpty())
        }
    }

    // An older build submitted an owed fix whose only change the registry now retires. The sender ends its entry, waiting or already sent,
    // with nothing to send, and the item that waits on its gesture resolves: the account holds everything of the fix the registry keeps.
    @Test fun anOwedFixWhoseOnlyChangeTheRegistryRetiresResolvesWhenItsEntryEndsEmpty() = runBlocking {
        for (sent in listOf(false, true)) {
            val server = EngineRoomFixture.server()
            val submitted = engine().use { local ->
                val gym = EngineTraining(local)
                gym.startSession(SessionStart("session01", 1_000))
                gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
                gym.fixSet("session01", "set00001", SetFix(note = "Original"))
                gym.prepareAdoption()
                signIn(local, server); pull(local, server); push(local, server)
                gym.reconcileImports()
                if (sent) assertNotNull(local.nextPush())
                local.snapshot()
            }
            val gesture = sources(engine(submitted)).single { it["kind"] == Json.of("operation") }.member("submissionGesture").str()
            val older = submitted.with("replicas" to Json.Arr(submitted.member("replicas").arr().map { replica ->
                replica.with("outbox" to Json.Arr(replica.member("outbox").arr().map { entry ->
                    if (entry.member("gestureId").str() != gesture) entry else {
                        val delta = entry.member("intent").member("d").arr().single()
                        val update = Json.objectOf("t" to delta.member("t"), "id" to delta.member("id")).with("born" to delta["born"],
                            "f" to Json.objectOf("rpe" to Json.array(Json.of(8.5), entry.member("stamp"))))
                        entry.with("intent" to entry.member("intent").with("d" to Json.array(update)))
                    }
                }))
            }))
            engine(older).use { upgraded ->
                val gym = EngineTraining(upgraded)
                push(upgraded, server); gym.reconcileImports()
                assertEquals(Json.of("resolved"), sources(upgraded).single { it["kind"] == Json.of("operation") }["state"])
                assertFalse(gym.imports.hasOwedSets("session01"))
                assertEquals(emptyList<ImportRecovery>(), gym.imports.reviewWorkouts())
                assertEquals(emptyList<ImportRefusal>(), gym.imports.refusals())
                assertTrue(upgraded.notices("gym").notices.value.isEmpty())
                assertTrue(outbox(upgraded).isEmpty())
            }
        }
    }

    @Test fun anOlderAppsDismissedSetRefusalIsRecoveredOnceWithItsCompleteSavedSource() = runBlocking {
        val server = EngineRoomFixture.server()
        lateinit var original: TrainingSet
        val submitted = engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
            gym.fixSet("session01", "set00001", SetFix(note = "Original"))
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            original = gym.imports.operations().single().entry.set
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).finishSession("session01", 3_000); push(other, server)
            }
            // Released adoption queued SetWrite without the source's note and resolved immediately.
            gym.appendSet("session01", SetWrite(original))
            local.commit(scope) { context ->
                val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                    val items = journal.member("items").obj().mapValues { (_, item) ->
                        if (item["kind"] == Json.of("operation")) Json.Obj((item.obj() + ("state" to Json.of("resolved"))).toList()) else item
                    }
                    DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                }
                Gesture(emptyList(), local = writes) to Unit
            }
            gym.finishSession("session01", 4_000)
            local.snapshot()
        }
        val refused = Engine.memory(SyncSchema.registry, submitted, clock = object : EngineClock { override fun now() = 100_000L }).use { old ->
            push(old, server)
            assertTrue(EngineTraining(old).details().flatMap { it.sets }.isEmpty())
            assertTrue(old.notices("gym").notices.value.any { it.code.text == "session-finished" })
            old.notices("gym").notices.value.forEach { old.dismissNotice(it.id) }
            old.snapshot()
        }
        val recovered = engine(refused).use { upgraded ->
            repeat(12) { EngineTraining(upgraded).reconcileImports(); push(upgraded, server); pull(upgraded, server) }
            assertFalse(WorkoutImports(upgraded).hasOwedSets("session01"))
            upgraded.snapshot()
        }
        engine(recovered).use { reopened ->
            repeat(12) { EngineTraining(reopened).reconcileImports(); push(reopened, server); pull(reopened, server) }
            val sets = EngineTraining(reopened).details().flatMap { it.sets }
            assertEquals(original, sets.single().copy(id = original.id, setNumber = original.setNumber))
            assertEquals(2, EngineTraining(reopened).details().size)
            assertTrue(EngineTraining(reopened).details().all { !it.session.isOpen })
            assertTrue(outbox(reopened).isEmpty())
            assertTrue(WorkoutImports(reopened).refusals().isEmpty())
        }
    }

    @Test fun v5RecoverySurvivesLostReceiptsAndRestartAtEveryPhaseAndWaitsForTheStartPull() = runBlocking {
        val server = EngineRoomFixture.oldServer()
        var snapshot = stranded(server)
        lateinit var original: TrainingSet
        engine(snapshot).use { local ->
            original = WorkoutImports(local).refusals().single().sets.single()
            WorkoutImports(local).retry(original.id)
            snapshot = local.snapshot()
        }
        listOf("gym.start", null, "gym.finish").forEachIndexed { phase, command ->
            engine(snapshot).use { local ->
                pull(local, server)
                EngineTraining(local).reconcileImports()
                val request = local.nextPush()!!
                assertEquals(command, request.member("intents").arr().single()["cmd"]?.get("name")?.str())
                assertEquals(200, server.push(request, Credential.Account("A"), 100_000).status)
                snapshot = local.snapshot()
            }
            engine(snapshot).use { restarted ->
                val replay = restarted.nextPush()!!
                val reply = server.push(replay, Credential.Account("A"), 100_000)
                restarted.onPushResponse(replay, SyncResponse(reply.status, reply.body), timing)
                EngineTraining(restarted).reconcileImports()
                if (phase == 0) {
                    assertNull("Start acknowledgment alone cannot queue the set", restarted.nextPush())
                    assertEquals("set", sources(restarted).single { it["kind"] == Json.of("operation") }.member("recoveryPhase").str())
                }
                assertTrue(WorkoutImports(restarted).refusals().isEmpty())
                snapshot = restarted.snapshot()
            }
        }
        engine(snapshot).use { local ->
            pull(local, server)
            repeat(3) { EngineTraining(local).reconcileImports(); push(local, server) }
            val workouts = EngineTraining(local).details()
            assertEquals(2, workouts.size)
            assertTrue(workouts.all { !it.session.isOpen })
            assertEquals(original, workouts.flatMap { it.sets }.single { it.id != "standing1" }.copy(id = original.id, setNumber = original.setNumber))
            assertFalse(WorkoutImports(local).hasOwedSets("session01"))
            assertTrue(outbox(local).isEmpty())
        }
    }

    // A start an earlier build queued joins the workout another phone opened first: the controls this phone kept under the id it minted
    // follow it to the joined workout, where `restoreControls` reads them.
    @Test fun aStartTheServerJoinsToTheOpenWorkoutTakesTheControlsThisPhoneKeptForIt() {
        val server = EngineRoomFixture.server()
        engine().use { other ->
            signIn(other, server)
            runBlocking { EngineTraining(other).startSession(SessionStart("session00", testNow)) }
            push(other, server)
        }
        Engine.memory(SyncSchema.registry, clock = object : EngineClock { override fun now() = testNow },
            deviceHooks = DeviceHooks(renameKey = EngineTraining.deviceHooks.renameKey)).use { local ->
            signIn(local, server)
            val controls = mapOf("movementOrder" to Json.array(Json.of("back-squat")), "movement" to Json.of("back-squat"),
                "rack" to Json.objectOf("version" to Json.of(1), "hidden" to Json.of(true)))
            local.commit(scope, Gesture(emptyList(), command = Command(Gym.Commands.start, Json.objectOf("id" to Json.of("session01"),
                "startedAt" to Json.of(testNow), "joinOpenSession" to Json.of(true))),
                predict = listOf(Change.create(Gym.Types.session, NewID.Given(RecordID("session01")), mapOf("startedAt" to Json.of(testNow)))),
                local = controls.map { (kind, value) -> DeviceWrite("$kind:session01", value) }))
            push(local, server)
            assertEquals(controls.mapKeys { (kind, _) -> "$kind:session00" }, local.read(scope) { reader ->
                controls.keys.flatMap { listOf("$it:session00", "$it:session01") }.mapNotNull { key -> reader.device(key)?.let { key to it } }.toMap() })
        }
    }

    // A set this phone deleted from the workout its start minted names that workout in its row; once the server joins the start to the
    // workout another phone opened, the row names the joined one, the id the pending-workout read reports.
    @Test fun aStartTheServerJoinsToTheOpenWorkoutTakesTheDeletedSetRowsToIt() {
        val server = EngineRoomFixture.server()
        engine().use { other ->
            signIn(other, server)
            runBlocking { EngineTraining(other).startSession(SessionStart("session00", testNow)) }
            push(other, server)
        }
        Engine.memory(SyncSchema.registry, clock = object : EngineClock { override fun now() = testNow },
            deviceHooks = EngineTraining.deviceHooks).use { local ->
            signIn(local, server)
            val key = "rack:deletedSet0123456789abcdef0123456789abcdef"
            local.commit(scope, Gesture(emptyList(), command = Command(Gym.Commands.start, Json.objectOf("id" to Json.of("session01"),
                "startedAt" to Json.of(testNow), "joinOpenSession" to Json.of(true))),
                predict = listOf(Change.create(Gym.Types.session, NewID.Given(RecordID("session01")), mapOf("startedAt" to Json.of(testNow)))),
                local = listOf(DeviceWrite(key, Json.objectOf("setId" to Json.of("set000001"), "sessionId" to Json.of("session01"))))))
            push(local, server)
            assertEquals(Json.objectOf("setId" to Json.of("set000001"), "sessionId" to Json.of("session00")), local.read(scope) { it.device(key) })
        }
    }

    private fun signIn(engine: Engine, server: ModelServer) {
        val hello = server.hello(Credential.Account("A"), testNow)
        engine.onHello(SyncResponse(hello.status, hello.body), timing)
        assertTrue(engine.signIn("A", emptyMap(), serverSchema = hello.body!!.member("schema").long()).member("complete").bool())
    }

    private fun pull(engine: Engine, server: ModelServer) {
        val request = engine.pullRequest(listOf(scope))!!
        val reply = server.pull(request, Credential.Account("A"), testNow)
        assertEquals(200, reply.status)
        engine.onPullResponse(request, SyncResponse(reply.status, reply.body), timing)
    }

    private fun push(engine: Engine, server: ModelServer) {
        while (true) {
            val request = engine.nextPush() ?: break
            val reply = server.push(request, Credential.Account("A"), testNow)
            assertEquals(200, reply.status)
            engine.onPushResponse(request, SyncResponse(reply.status, reply.body), timing)
            pull(engine, server)
        }
    }

    private fun refuseNext(engine: Engine, code: String, at: Int? = null) {
        val request = (if (at == null) engine.nextPush() else engine.nextPush(at))!!
        val n = request.member("intents").arr().single().member("n")
        engine.onPushResponse(request, SyncResponse(200, Json.objectOf("epoch" to Json.of("ep-1"), "as" to Json.of("A"), "lastN" to n,
            "results" to Json.array(Json.objectOf("n" to n, "s" to Json.of("refused"), "code" to Json.of(code))))), timing)
    }

    // The account holds an open workout of its own before the phone signs in.
    private suspend fun accountWorkout(server: ModelServer) = engine().use { remote ->
        signIn(remote, server); pull(remote, server)
        EngineTraining(remote).startSession(SessionStart("existing1", 500)); push(remote, server)
    }

    private suspend fun stranded(server: ModelServer, write: Owed = Owed.Append, standingCount: Int = 1): Json = engine().use { local ->
        val gym = EngineTraining(local)
        gym.startSession(SessionStart("session01", 1_000))
        gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
        gym.fixSet("session01", "set00001", SetFix(note = "Original"))
        gym.prepareAdoption()
        signIn(local, server); pull(local, server); push(local, server)
        gym.appendSet("session01", SetWrite("standing1", "back-squat", 80.0, 8, 2_500))
        gym.fixSet("session01", "standing1", SetFix(note = "Standing"))
        if (standingCount > 1) local.commit(scope, Gesture((2..standingCount).map { number ->
            Change.create("set", NewID.Given(RecordID("standing$number")), mapOf(
                "sessionId" to Json.of("session01"), "exerciseId" to Json.of("back-squat"), "weightKg" to Json.of(80.0),
                "reps" to Json.of(8), "completedAt" to Json.of(2_500)))
        }, atomic = true))
        push(local, server)
        local.commit(scope, Gesture(emptyList(), command = Command("gym.finish",
            Json.objectOf("sessionId" to Json.of("session01"), "finishedAt" to Json.of(3_000)))))
        push(local, server)
        if (standingCount <= 200) { correct(local, gym.session("session01")!!.sets, "Evening"); push(local, server) }
        repeat(10) { if (local.read(scope) { it.checkpoint().cleanSeq == null }) pull(local, server) }
        assertNotNull(local.read(scope) { it.checkpoint().cleanSeq })
        val imports = WorkoutImports(local)
        val operation = imports.operations().single()
        if (write != Owed.Append) local.commit(scope) { context ->
            val saved = context.devices(WorkoutImports.journalPrefix).entries.single { operation.token in it.value.member("items").obj() }
            val items = saved.value.member("items").obj().toMutableMap()
            val item = items.getValue(operation.token)
            val source = Json.Obj((item.member("source").obj() + ("write" to Json.of(write.name))).toList())
            items[operation.token] = Json.Obj((item.obj() + ("source" to source)).toList())
            Gesture(emptyList(), local = listOf(DeviceWrite(saved.key,
                Json.Obj((saved.value.obj() + ("items" to Json.Obj(items.toList()))).toList())))) to Unit
        }
        imports.refuseOperation(imports.operations().single(), "session-finished")
        local.snapshot()
    }

    private fun correct(local: Engine, sets: List<TrainingSet>, name: String) {
        local.commit(scope) { context -> Gesture(emptyList(), command = Command("gym.correctSession",
            Json.objectOf("sessionId" to Json.of("session01"), "requestId" to Json.of(context.opaqueID()),
                "startedAt" to Json.of(1_000), "finishedAt" to Json.of(3_000), "routineName" to Json.of(name),
                "sets" to Json.Arr(sets.map { set -> Json.objectOf("id" to Json.of(set.id), "exerciseId" to Json.of(set.exerciseId),
                    "setNumber" to Json.of(set.setNumber ?: 2), "weightKg" to Json.of(set.weightKg), "reps" to Json.of(set.reps),
                    "completedAt" to Json.of(set.completedAtMs), "note" to Json.of(set.note)) })))) to Unit }
    }

    @Test fun aFinishedSetRefusalSurvivesRestartAndRetryPreservesBothSetsAndNewerEdits() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server, Owed.Fix)).use { local ->
            val imports = WorkoutImports(local)
            val original = imports.refusals().single().sets.single()
            val standing = EngineTraining(local).session("session01")!!.sets.single()
            assertEquals(setOf(original.id), imports.retainedOperationSetIds())
            imports.retry(original.id)
            EngineTraining(local).reconcileImports()
            assertTrue(imports.hasOwedSets("session01"))
            assertTrue(imports.operations().isEmpty())
            assertEquals("recovering", sources(local).single { it["kind"] == Json.of("operation") }.member("state").str())
            assertEquals("gym.correctSession", outbox(local).single().member("intent").member("cmd").member("name").str())
            engine(local.snapshot()).use { reopened ->
                push(reopened, server)
                assertTrue(WorkoutImports(reopened).operations().isEmpty())
                assertEquals(original.copy(setNumber = 2), EngineTraining(reopened).session("session01")!!.sets.first())
                engine().use { other ->
                    signIn(other, server); pull(other, server)
                    EngineTraining(other).fixSet("session01", original.id, SetFix(weightKg = 62.5, note = "Newer"))
                    push(other, server)
                }
                pull(reopened, server)
                val restored = EngineTraining(reopened)
                restored.reconcileImports(); push(reopened, server)
                assertEquals(listOf(original.copy(weightKg = 62.5, note = "Newer", setNumber = 2), standing), restored.session("session01")!!.sets)
                assertEquals(Json.of("Evening"), reopened.read(scope) { it.confirmed("session", RecordID("session01")) }!!.values["displayName"])
                assertEquals(3_000L, restored.session("session01")!!.session.finishedAtMs)
                assertFalse(WorkoutImports(reopened).hasOwedSets("session01"))
                assertEquals(emptySet<String>(), WorkoutImports(reopened).retainedOperationSetIds())
                assertTrue(WorkoutImports(reopened).refusals().isEmpty())
            }
        }
    }

    @Test fun recoveryCommitFailureRollsBackAndACrashAfterCommitRetainsTheQueuedCorrection() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server)).use { local ->
            val imports = WorkoutImports(local)
            imports.retry("set00001")
            val operation = imports.operations().single()
            val before = local.snapshot()
            local.failNextCommit()
            assertThrows(CommitFailure::class.java) { imports.recoverFinishedOperation(operation) }
            assertEquals(before, local.snapshot())
            local.crashAfterTransactions(1)
            assertThrows(EngineCrash::class.java) { imports.recoverFinishedOperation(operation) }
            engine(local.snapshot()).use { reopened ->
                assertEquals(setOf("set00001"), WorkoutImports(reopened).retainedOperationSetIds())
                assertEquals(1, outbox(reopened).size)
                push(reopened, server)
                EngineTraining(reopened).reconcileImports(); push(reopened, server)
                assertEquals(operation.entry.set.copy(setNumber = 2), EngineTraining(reopened).session("session01")!!.sets.first())
                assertTrue(outbox(reopened).isEmpty())
                assertFalse(WorkoutImports(reopened).hasOwedSets("session01"))
            }
        }
    }

    @Test fun recoveryPreservesConcurrentSetEditsAndRetriesConcurrentAdditionsFromTheLatestWorkout() = runBlocking {
        for (adding in listOf(false, true)) {
            val server = EngineRoomFixture.server()
            engine(stranded(server)).use { local ->
                val imports = WorkoutImports(local)
                imports.retry("set00001")
                EngineTraining(local).reconcileImports()
                val priorRequest = outbox(local).single().member("intent").member("cmd").member("args").member("requestId")
                engine().use { other ->
                    signIn(other, server); pull(other, server)
                    val remote = EngineTraining(other)
                    if (adding) correct(other, remote.session("session01")!!.sets + TrainingSet("another01", "bench-press", setNumber = 1,
                        weightKg = 45.0, reps = 10, completedAtMs = 2_600), "Changed")
                    else remote.fixSet("session01", "standing1", SetFix(weightKg = 82.5, note = "Changed"))
                    push(other, server)
                }
                push(local, server)
                if (adding) {
                    assertEquals("recovery-stale", imports.refusals().single().code)
                    assertEquals(setOf("set00001"), imports.retainedOperationSetIds())
                    assertFalse(EngineTraining(local).session("session01")!!.sets.any { it.id == "set00001" })
                    imports.retry("set00001")
                    EngineTraining(local).reconcileImports()
                    assertNotEquals(priorRequest, outbox(local).single().member("intent").member("cmd").member("args").member("requestId"))
                    push(local, server)
                }
                EngineTraining(local).reconcileImports(); push(local, server)
                val restored = EngineTraining(local).session("session01")!!.sets
                if (adding) {
                    assertEquals(setOf("set00001", "standing1", "another01"), restored.map { it.id }.toSet())
                    assertEquals(Json.of("Changed"), local.read(scope) { it.confirmed("session", RecordID("session01")) }!!.values["displayName"])
                } else {
                    assertEquals(82.5, restored.single { it.id == "standing1" }.weightKg, 0.0)
                    assertEquals("Changed", restored.single { it.id == "standing1" }.note)
                }
                assertTrue(imports.refusals().isEmpty())
                assertFalse(imports.hasOwedSets("session01"))
            }
        }
    }

    @Test fun staleOperationSnapshotsCannotResolveAQueuedRepairOrRefuseAnAcknowledgedOne() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server)).use { local ->
            val imports = WorkoutImports(local)
            imports.retry("set00001")
            val operation = imports.operations().single()
            assertTrue(imports.recoverFinishedOperation(operation))
            val queued = local.snapshot()
            EngineTraining(local).reconcileOperation(operation)
            imports.refuseOperation(operation, "session-finished")
            assertEquals(queued, local.snapshot())
            push(local, server)
            EngineTraining(local).reconcileOperation(operation)
            imports.refuseOperation(operation, "session-finished")
            assertTrue(imports.operations().isEmpty())
            assertTrue(imports.refusals().isEmpty())
            EngineTraining(local).reconcileImports(); push(local, server)
            assertFalse(imports.hasOwedSets("session01"))
        }
    }

    @Test fun recoveryAddsASetToAWorkoutAlreadyHoldingMoreThanTwoHundredSets() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server, standingCount = 201)).use { local ->
            val gym = EngineTraining(local)
            val standing = gym.session("session01")!!.sets
            assertEquals(201, standing.size)
            val imports = WorkoutImports(local)
            val original = imports.refusals().single().sets.single()
            imports.retry(original.id)
            gym.reconcileImports()
            val command = outbox(local).single().member("intent").member("cmd").member("args")
            assertEquals(Json.of(true), command.member("preserveOtherSets"))
            assertEquals(listOf(original.id), command.member("sets").arr().map { it.member("id").str() })
            push(local, server)
            assertEquals(listOf(original.copy(setNumber = 202)) + standing, gym.session("session01")!!.sets)
            assertTrue(imports.refusals().isEmpty())
            assertFalse(imports.hasOwedSets("session01"))
        }
    }

    @Test fun transportRefusalsWithoutACommandReceiptKeepRecoveryRetryableAfterRestart() = runBlocking {
        for (status in listOf(400, 413)) {
            val server = EngineRoomFixture.server()
            engine(stranded(server)).use { local ->
                val imports = WorkoutImports(local)
                imports.retry("set00001")
                EngineTraining(local).reconcileImports()
                val source = sources(local).single { it["kind"] == Json.of("operation") }.member("source")
                val request = local.nextPush()!!
                local.onPushResponse(request, SyncResponse(status), timing)
                assertTrue(outbox(local).isEmpty())
                imports.reconcileConfirmed()
                assertEquals("recovery-retry", imports.refusals().single().code)
                assertEquals(source, sources(local).single { it["kind"] == Json.of("operation") }.member("source"))
                engine(local.snapshot()).use { reopened ->
                    WorkoutImports(reopened).retry("set00001")
                    repeat(8) { EngineTraining(reopened).reconcileImports(); push(reopened, server); pull(reopened, server) }
                    val recovered = EngineTraining(reopened).details().flatMap { it.sets }.single { it.id != "standing1" }
                    assertEquals(diskJson.decodeFromString(OwedSet.serializer(), source.jcs).set,
                        recovered.copy(id = "set00001", setNumber = null))
                    assertFalse(WorkoutImports(reopened).hasOwedSets("session01"))
                    assertTrue(WorkoutImports(reopened).refusals().isEmpty())
                }
            }
        }
    }

    @Test fun aLostRecoveryReceiptReplaysWithoutChangingANewerSetEdit() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server)).use { local ->
            WorkoutImports(local).retry("set00001")
            EngineTraining(local).reconcileImports()
            val request = local.nextPush()!!
            val reply = server.push(request, Credential.Account("A"), 100_000)
            assertEquals(200, reply.status)
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).fixSet("session01", "set00001", SetFix(note = "Newer"))
                push(other, server)
            }
            engine(local.snapshot()).use { reopened ->
                push(reopened, server)
                EngineTraining(reopened).reconcileImports(); push(reopened, server)
                val recovered = EngineTraining(reopened).session("session01")!!.sets.single { it.id == "set00001" }
                assertEquals("Newer", recovered.note)
                assertFalse(WorkoutImports(reopened).hasOwedSets("session01"))
                assertTrue(WorkoutImports(reopened).refusals().isEmpty())
                assertEquals(2, EngineTraining(reopened).session("session01")!!.sets.size)
            }
        }
    }

    @Test fun aStaleFixCannotWriteAfterRecoveryAcknowledgmentAndNewerEdits() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server, Owed.Fix)).use { local ->
            val imports = WorkoutImports(local)
            val gym = EngineTraining(local)
            imports.retry("set00001")
            val stale = imports.operations().single()
            gym.reconcileImports(); push(local, server)
            engine().use { other ->
                signIn(other, server); pull(other, server)
                EngineTraining(other).fixSet("session01", "set00001", SetFix(weightKg = 92.5, reps = 12, note = "Newer"))
                push(other, server)
            }
            pull(local, server)
            val before = local.snapshot()
            gym.reconcileOperation(stale)
            imports.refuseOperation(stale, "session-finished")
            assertTrue(imports.recoverFinishedOperation(stale))
            assertEquals(before, local.snapshot())
            assertEquals(stale.entry.set.copy(setNumber = 2, weightKg = 92.5, reps = 12, note = "Newer"), gym.session("session01")!!.sets.first())
        }
    }

    @Test fun aStaleFixCannotResolveOrRefuseACorrectedRetrySource() = runBlocking {
        val server = EngineRoomFixture.server()
        engine(stranded(server, Owed.Fix)).use { local ->
            val imports = WorkoutImports(local)
            val gym = EngineTraining(local)
            imports.retry("set00001")
            val stale = imports.operations().single()
            imports.refuseOperation(stale, "session-finished")
            val corrected = stale.entry.copy(set = stale.entry.set.copy(note = "Corrected recovery note", reps = 7))
            local.commit(scope) { context ->
                val writes = context.devices(WorkoutImports.journalPrefix).map { (key, journal) ->
                    val items = journal.member("items").obj().mapValues { (token, item) ->
                        if (token != stale.token) item else Json.Obj((item.obj() + ("source" to
                            Json.parse(diskJson.encodeToString(OwedSet.serializer(), corrected)))).toList())
                    }
                    DeviceWrite(key, Json.Obj((journal.obj() + ("items" to Json.Obj(items.toList()))).toList()))
                }
                Gesture(emptyList(), local = writes) to Unit
            }
            imports.retry("set00001")
            val before = local.snapshot()
            gym.reconcileOperation(stale)
            imports.refuseOperation(stale, "session-finished")
            assertTrue(imports.recoverFinishedOperation(stale))
            assertEquals(before, local.snapshot())
            assertEquals(corrected, imports.operations().single().entry)
            gym.reconcileImports(); push(local, server)
            assertEquals(corrected.set.copy(setNumber = 2), gym.session("session01")!!.sets.first())
            assertFalse(imports.hasOwedSets("session01"))
        }
    }

    @Test fun repackagingLinkedAnonymousHistoryRollsBackOnCrashAndResumesWithOneDurableImport() = runBlocking {
        engine().use { local ->
            val gym = EngineTraining(local)
            val exercise = gym.createExercise(ExerciseWrite("exercise1", "Custom", "isolation", "machine"))
            val routine = gym.createRoutine(RoutineWrite("routine01", "Original", 0, listOf(RoutineEntryWrite(exercise.id, listOf(SetTarget(5, 60.0))))))
            val row = finished().copy(session = finished().session.copy(routineId = routine.id, plan = PlanSnapshot(routine)),
                sets = listOf(finished().sets.single().copy(exerciseId = exercise.id)), deleted = emptyList())
            val imports = WorkoutImports(local)
            val before = local.snapshot(); val born = local.read(scope) { it.drawn("routine", RecordID(routine.id))!!.born }
            local.failNextCommit(); assertThrows(CommitFailure::class.java) { imports.prepare(row) }
            assertEquals(before, local.snapshot())
            imports.prepare(row)
            assertEquals(3, outbox(local).size)
            val intent = outbox(local).single { it.member("intent")["cmd"] != null }.member("intent")
            assertEquals("gym.importSession", intent.member("cmd").member("name").str())
            assertEquals(born!!.json, intent.member("d").arr().single().member("born"))
            assertEquals(row, imports.retainedWorkouts().single())
            engine(local.snapshot()).use { reopened ->
                val stable = reopened.snapshot(); WorkoutImports(reopened).prepare(row)
                assertEquals(stable, reopened.snapshot()); assertEquals(3, outbox(reopened).size)
                assertEquals(row, WorkoutImports(reopened).retainedWorkouts().single())
            }
        }
    }

    // Signed out: a routine, a workout from it with one logged set, then Coach's proposal and what its turn wrote in one gesture, guarding the plan.
    private suspend fun proposalOverWorkout(local: Engine, gym: EngineTraining, entries: List<RoutineEntry> = swapped) {
        testNow = 200_000
        val routine = gym.createRoutine(RoutineWrite("routine01", "Push A", 0, pushA.map { RoutineEntryWrite(it, listOf(SetTarget(8, 40.0))) }))
        gym.startSession(SessionStart("session01", 100_000, routine.id))
        gym.appendSet("session01", SetWrite("set00001", "bench-press", 40.0, 8, 100_100))
        local.commit(scope) { context ->
            val read = Reader(context, scope, Moment(Instant(context.now), FixedZone(0)), local.registry)
            val proposing = ProposeWorkout(Id("wp000000000000001", WorkoutProposal), Id("session01", DomainSession), entries, "Sore shoulder")
            val gesture = (proposing.proposed(proposing.load(read)) as Proposed.Minted).plan.gesture(scope, local.registry)
            gesture.changes += Change.create("thread", NewID.Given(RecordID("thread0000000001")), mapOf("title" to Json.of("Sore shoulder")))
            gesture.atomic = true
            gesture to Unit
        }
    }
    private val pushA = listOf("bench-press", "overhead-press", "incline-dumbbell-press", "cable-fly")
    private fun domainEntry(movement: String, reps: Int = 8, kg: Double = 40.0) = RoutineEntry(Id(movement, DomainExercise), listOf(DomainTarget(reps, kg)))
    private val swapped get() = listOf(domainEntry("bench-press"), domainEntry("dumbbell-bench-press", 10, 20.0), domainEntry("overhead-press"), domainEntry("cable-fly"))
    private class Telling : Telemetry {
        val failures = mutableListOf<Pair<String, Map<String, String>>>()
        override fun event(name: String, properties: Map<String, String>) {}
        override fun failure(operation: String, error: Throwable, properties: Map<String, String>) { failures += operation to properties }
    }
    private fun accountHolds(server: ModelServer, type: String, id: String): Boolean = engine().use { remote ->
        signIn(remote, server); pull(remote, server)
        remote.read(scope) { it.confirmed(type, RecordID(id))?.isVisible == true }
    }

    @Test fun aProposalASignedOutWorkoutHeldStandsOnTheAccountPendingOverThePlanItHolds() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val telling = Telling()
            val gym = EngineTraining(local, telemetry = telling)
            proposalOverWorkout(local, gym)
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            assertEquals(emptyList<String>(), local.notices("gym").notices.value.map { it.code.text })
            assertEquals(listOf("wp000000000000001"), WorkoutImports(local).owedProposals().map { it.proposal.id.record.string })
            gym.reconcileImports()
            assertEquals(listOf(listOf("workoutProposal"), listOf("set")), outbox(local).map { entry -> entry.member("intent").member("d").arr().map { it.member("t").str() } })
            push(local, server)
            assertEquals(emptyList<String>(), local.notices("gym").notices.value.map { it.code.text })
            assertEquals(emptyList<ImportProposal>(), WorkoutImports(local).owedProposals())
            assertEquals(emptyList<Pair<String, Map<String, String>>>(), telling.failures)
            val standing = gym.workoutProposals().single()
            assertEquals(ProposalState.Pending, standing.state)
            assertEquals(null, standing.stale)
            assertEquals(2, standing.changeCount)
            assertEquals(listOf("wp000000000000001"), gym.workoutProposals().map { it.id })
            assertTrue(accountHolds(server, "thread", "thread0000000001"))
            gym.decideWorkoutProposal("wp000000000000001", applying = true)
            push(local, server)
            assertEquals(listOf("bench-press", "dumbbell-bench-press", "overhead-press", "cable-fly"),
                gym.session("session01")!!.session.plan!!.entries.map { it.exerciseId })
            assertEquals(ProposalState.Applied, gym.workoutProposals().single().state)
        }
    }

    @Test fun aSetLoggedAfterTheProposalOnAMovementItChangesReadsItOutOfDateAsItDidOnThisPhone() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val telling = Telling()
            val gym = EngineTraining(local, telemetry = telling)
            proposalOverWorkout(local, gym)
            gym.appendSet("session01", SetWrite("set00002", "incline-dumbbell-press", 40.0, 8, 100_200))
            assertEquals("You logged Incline Dumbbell Press since this suggestion. Nothing was applied.", gym.workoutProposals().single().staleWhy.spelled())
            gym.prepareAdoption()
            gym.reconcileImports()
            assertEquals(listOf("gym.start"), outbox(local).mapNotNull { it.member("intent")["cmd"]?.member("name")?.str() })
            assertEquals(emptyList<String>(), outbox(local).flatMap { entry -> entry.member("intent")["d"]?.arr().orEmpty().filter { it.member("t") == Json.of("set") }.map { it.member("id").str() } })
            signIn(local, server); pull(local, server); push(local, server)
            gym.reconcileImports(); push(local, server)
            assertEquals(emptyList<String>(), local.notices("gym").notices.value.map { it.code.text })
            assertEquals(emptyList<Pair<String, Map<String, String>>>(), telling.failures)
            assertEquals("You logged Incline Dumbbell Press since this suggestion. Nothing was applied.", gym.workoutProposals().single().staleWhy.spelled())
        }
    }

    @Test fun aFinishedWorkoutsProposalHasNothingLeftToApplyAndWhatItsTurnWroteReachesTheAccount() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val telling = Telling()
            val gym = EngineTraining(local, telemetry = telling)
            proposalOverWorkout(local, gym)
            gym.finishSession("session01", 100_200)
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            gym.reconcileImports(); push(local, server)
            assertEquals(emptyList<String>(), local.notices("gym").notices.value.map { it.code.text })
            assertEquals(emptyList<ImportProposal>(), WorkoutImports(local).owedProposals())
            assertEquals(emptyList<Proposal>(), gym.workoutProposals())
            assertEquals(emptyList<Pair<String, Map<String, String>>>(), telling.failures)
            assertTrue(accountHolds(server, "thread", "thread0000000001"))
            assertTrue(accountHolds(server, "session", "session01"))
        }
    }

    @Test fun aProposalWaitsOutTheAccountsOwnWorkoutAndKeepCloses() = runBlocking {
        val server = EngineRoomFixture.server()
        accountWorkout(server)
        engine().use { local ->
            val telling = Telling()
            val gym = EngineTraining(local, telemetry = telling)
            proposalOverWorkout(local, gym)
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            local.notices("gym").notices.value.forEach { local.dismissNotice(it.id) }
            assertEquals("session-open", WorkoutImports(local).refusals().single().code)
            gym.reconcileImports(); push(local, server)
            assertEquals(listOf("wp000000000000001"), WorkoutImports(local).owedProposals().map { it.proposal.id.record.string })
            WorkoutImports(local).keepWorkout("session01")
            assertEquals(emptyList<ImportProposal>(), WorkoutImports(local).owedProposals())
            assertEquals(emptyList<Pair<String, Map<String, String>>>(), telling.failures)
        }
    }

    @Test fun aProposalTheAccountNoLongerTakesReportsUnderItsOperationOnce() = runBlocking {
        val server = EngineRoomFixture.server()
        engine().use { local ->
            val telling = Telling()
            val gym = EngineTraining(local, telemetry = telling)
            proposalOverWorkout(local, gym)
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            engine().use { remote ->
                signIn(remote, server); pull(remote, server)
                EngineTraining(remote).appendSet("session01", SetWrite("set00009", "incline-dumbbell-press", 40.0, 8, 100_300)); push(remote, server)
            }
            pull(local, server)
            gym.reconcileImports(); push(local, server)
            gym.reconcileImports()
            assertEquals(listOf("gym.reissueWorkoutProposal" to mapOf("outcome" to "plan-logged")), telling.failures)
            assertEquals(emptyList<ImportProposal>(), WorkoutImports(local).owedProposals())
        }
    }

    @Test fun anOpenWorkoutMeetingTheAccountsOwnKeepsEverySetAndKeepImportsThemInPerformedOrder() = runBlocking {
        val server = EngineRoomFixture.server()
        accountWorkout(server)
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            listOf("original1" to 2_000L, "zzzzzzzz" to 2_500L, "aaaaaaaa" to 2_500L, "fourth01" to 3_000L).forEach { (id, at) ->
                gym.appendSet("session01", SetWrite(id, "back-squat", 60.0, 5, at))
            }
            gym.prepareAdoption()
            assertEquals(4, WorkoutImports(local).retainedWorkouts().single().sets.size)
            signIn(local, server); pull(local, server); push(local, server)
            local.notices("gym").notices.value.forEach { local.dismissNotice(it.id) }
            engine(local.snapshot()).use { reopened ->
                val imports = WorkoutImports(reopened)
                assertEquals(4, imports.retainedWorkouts().single().sets.size)
                assertEquals("session-open", imports.refusals().single().code)
                imports.keepWorkout("session01")
                val command = outbox(reopened).single().member("intent").member("cmd")
                assertEquals("gym.importSession", command.member("name").str()); assertEquals(3_000L, command.member("args").member("finishedAt").long())
                assertEquals(listOf("original1", "aaaaaaaa", "zzzzzzzz", "fourth01"), command.member("args").member("sets").arr().map { it.member("id").str() })
                assertTrue(imports.operations().isEmpty()); push(reopened, server)
                val actual = EngineTraining(reopened)
                assertTrue(actual.session("existing1")!!.session.isOpen)
                assertEquals(listOf(1, 2, 3, 4), actual.session("session01")!!.sets.map { it.setNumber })
            }
        }
    }

    @Test fun aFailedKeepRetainsTheFinishedSourceForRetryAfterRestart() = runBlocking {
        val server = EngineRoomFixture.server()
        accountWorkout(server)
        val (set, refused) = engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
            gym.fixSet("session01", "set00001", SetFix(note = "n".repeat(3_000)))
            val set = gym.session("session01")!!.sets.single()
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            assertEquals("session-open", WorkoutImports(local).refusals().single().code)
            set to local.snapshot()
        }
        engine(refused, pushMaxBytes = 800).use { limited ->
            val imports = WorkoutImports(limited)
            imports.keepWorkout("session01")
            val refusal = imports.refusals().single()
            assertEquals("too-large", refusal.code); assertEquals(2_000L, refusal.session!!.finishedAtMs); assertEquals(listOf(set), refusal.sets)
            val source = sources(limited).single { it["kind"] == Json.of("finished") && it["state"] == Json.of("refused") }
            assertEquals(set, diskJson.decodeFromString(OwedSet.serializer(), source.member("original").member("entries").member(set.id).jcs).set)
            assertTrue(outbox(limited).isEmpty()); assertTrue(imports.operations().isEmpty())
            engine(limited.snapshot()).use { reopened ->
                assertEquals(refusal, WorkoutImports(reopened).refusals().single())
                WorkoutImports(reopened).retry("session01")
                assertEquals("gym.importSession", outbox(reopened).single().member("intent").member("cmd").member("name").str())
                assertEquals(source.member("original"), sources(reopened).single { it["kind"] == Json.of("finished") && it["state"] == Json.of("queued") }.member("original"))
            }
        }
    }

    @Test fun refreshedFinishedSnapshotsPreserveExplicitCorrectionsToDefaultValues() = runBlocking {
        engine().use { local ->
            val gym = EngineTraining(local); gym.createExercise(ExerciseWrite("exercise1", "Custom", "isolation", "machine"))
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "exercise1", 60.0, 5, 2_000))
            gym.fixSet("session01", "set00001", SetFix(note = "Before"))
            gym.finishSession("session01", 3_000)
            fun row() = gym.details().single().let { SavedWorkout(it.session, it.sets) }
            val imports = WorkoutImports(local)
            imports.prepare(row())
            gym.fixSet("session01", "set00001", SetFix(note = ""))
            val corrected = row(); imports.prepare(corrected)
            val sets = outbox(local).single { it.member("intent")["cmd"] != null }.member("intent").member("cmd").member("args").member("sets").arr()
            assertNull(sets.single()["kind"]); assertEquals(Json.of(""), sets.single().member("note"))
            assertEquals(corrected, imports.retainedWorkouts().single())
        }
    }

    @Test fun anUnknownLocalBornPrerequisiteCannotPartiallyWriteTheCommandOrItsDeviceJournal() {
        engine().use { e ->
            val before = e.snapshot()
            assertThrows(CommitFailure::class.java) { e.commitWithPrerequisites(scope) {
                Gesture(listOf(Change.update("routine", RecordID("unknown1"))),
                    command = Command("gym.start", Json.objectOf("id" to Json.of("session01"), "startedAt" to Json.of(1_000))),
                    local = listOf(DeviceWrite(WorkoutImports.journalPrefix + "unknown", Json.of("original source")))) to Unit
            } }
            assertEquals(before, e.snapshot()); assertTrue(outbox(e).isEmpty())
        }
    }

    @Test fun anExplicitNumberingGapIsRetainedUntilThePersonRenumbersItsSets() {
        val row = finished().copy(sets = listOf(finished().sets.single().copy(setNumber = 2)), deleted = emptyList())
        engine().use { e ->
            val imports = WorkoutImports(e)
            imports.prepare(row)
            assertEquals("source-numbering", imports.refusals().single().code)
            assertEquals(2, imports.refusals().single().sets.single().setNumber)
            val original = sources(e).single().member("source")
            imports.replaceAndRetry(row.session.id, row.copy(sets = row.sets.map { it.copy(setNumber = 1) }))
            imports.retry(row.session.id)
            assertEquals(1, outbox(e).size); assertEquals(original, sources(e).single().member("original"))
        }
    }

    @Test fun explicitContiguousNumbersAreCheckedIndependentlyForEachMovement() {
        val row = finished().copy(sets = listOf(finished().sets.single().copy(setNumber = 1),
            finished().sets.single().copy(id = "set00002", exerciseId = "bench-press", setNumber = 1),
            finished().sets.single().copy(id = "set00003", setNumber = 2)), deleted = emptyList())
        engine().use { e ->
            WorkoutImports(e).prepare(row)
            assertTrue(WorkoutImports(e).refusals().isEmpty()); assertEquals(1, outbox(e).size)
        }
    }

    @Test fun anExplicitRefusalDiscardSurvivesReopenAndLeavesItsOriginalSourceOnThePhone() {
        engine().use { e ->
            WorkoutImports(e).prepare(finished(start = 101_000, finish = 103_000))
            val original = sources(e).single().member("source")
            WorkoutImports(e).discardRefusal("session01")
            engine(e.snapshot()).use { reopened ->
                val imports = WorkoutImports(reopened)
                assertTrue(imports.refusals().isEmpty()); assertTrue(imports.deletedSets().isEmpty())
                assertEquals(original, sources(reopened).single().member("source")); assertEquals("discarded", sources(reopened).single().member("state").str())
            }
        }
    }

    @Test fun strictFutureRefusalKeepsExactSourceAndExplicitCorrectionRetriesSameIds() {
        val row = finished(start = 101_000, finish = 103_000).copy(sets = listOf(finished().sets.single().copy(completedAtMs = 102_000)))
        engine().use { engine ->
            val imports = WorkoutImports(engine)
            imports.prepare(row)
            assertEquals(emptyList<Json>(), outbox(engine))
            assertEquals(listOf(ImportRefusal(row.session.id, row.session, row.sets, row.deleted, "bad-instant",
                WorkoutImports.reasonFor("bad-instant"))), imports.refusals())
            val retained = sources(engine).single().member("source")
            imports.retry(row.session.id)
            assertEquals(retained, sources(engine).single().member("source"))
            imports.replaceAndRetry(row.session.id, finished())
            assertEquals(1, outbox(engine).size)
            assertEquals(retained, sources(engine).single().member("original"))
            assertEquals("queued", sources(engine).single().member("state").str())
            assertEquals("session01", engine.read(scope) { it.drawn("session", RecordID("session01")) }!!.id.string)
        }
    }

    // A signed-out workout started from a routine that was deleted before sign-in. The phone refuses what the account would, before sending: the domain's import checks run over the saved copy.
    @Test fun aSavedWorkoutOnAMovementTheCatalogueLacksIsRefusedByThePhone() {
        val row = finished().copy(sets = listOf(finished().sets.single().copy(exerciseId = "ghost-movement")))
        engine().use { engine ->
            val imports = WorkoutImports(engine)
            imports.prepare(row)
            assertEquals(emptyList<Json>(), outbox(engine))
            assertEquals(listOf(ImportRefusal(row.session.id, row.session, row.sets, row.deleted, "unknown-exercise",
                WorkoutImports.reasonFor("unknown-exercise"))), imports.refusals())
            imports.replaceAndRetry(row.session.id, finished())
            assertEquals(1, outbox(engine).size)
            assertEquals(emptyList<ImportRefusal>(), imports.refusals())
        }
    }

    @Test fun anOpenSavedWorkoutRetriedWhileTheAccountTrainsIsRefusedByThePhone() = runBlocking {
        val server = EngineRoomFixture.server()
        accountWorkout(server)
        engine().use { local ->
            val gym = EngineTraining(local)
            gym.startSession(SessionStart("session01", 1_000))
            gym.appendSet("session01", SetWrite("set00001", "back-squat", 60.0, 5, 2_000))
            gym.prepareAdoption()
            signIn(local, server); pull(local, server); push(local, server)
            val imports = WorkoutImports(local)
            assertEquals("session-open", imports.refusals().single().code)
            imports.retry("session01")
            assertEquals("session-open", imports.refusals().single().code)
            assertEquals(emptyList<Json>(), outbox(local))
        }
    }

    @Test fun frozenPlanLineageRefusesMissingRoutineWithoutAlteration() {
        val row = finished().copy(session = finished().session.copy(routineId = "routine01",
            plan = PlanSnapshot("Original", listOf(PlanEntry("back-squat", listOf(SetTarget(5, 60.0)))))))
        engine().use { engine ->
            WorkoutImports(engine).prepare(row)
            val refusal = WorkoutImports(engine).refusals().single()
            assertEquals("frozen-plan-changed", refusal.code)
            assertEquals(row.session, refusal.session)
            assertEquals(row.sets, refusal.sets)
            assertEquals(emptyList<Json>(), outbox(engine))
        }
    }

    @Test fun refusalOfARoutineAtomicallyRetainsItsFoldedImportWithAVisibleRetryReason() = runBlocking {
        engine().use { engine ->
            val routine = EngineTraining(engine).createRoutine(RoutineWrite("routine01", "Original", 0,
                listOf(RoutineEntryWrite("back-squat", listOf(SetTarget(5, 60.0))))))
            val row = finished().copy(session = finished().session.copy(routineId = routine.id, plan = PlanSnapshot(routine)))
            WorkoutImports(engine).prepare(row)
            assertEquals(2, outbox(engine).size)
            engine.signIn("A", emptyMap())
            refuseNext(engine, "id-taken", at = 1)
            val refusal = WorkoutImports(engine).refusals().single()
            assertEquals("parent-dead", refusal.code)
            assertEquals(row.session, refusal.session)
            assertEquals(row.sets, refusal.sets)
            assertEquals(emptyList<Json>(), outbox(engine))
            assertEquals(1, engine.signOut().member("pending").long().toInt())
            engine(engine.snapshot()).use { reopened ->
                assertEquals(listOf(refusal), WorkoutImports(reopened).refusals())
            }
        }
    }

    @Test fun recoverableClockRefusalKeepsTheOriginalImportQueuedWithoutASecondSourceCount() {
        engine().use { engine ->
            WorkoutImports(engine).prepare(finished().copy(deleted = emptyList()))
            engine.signIn("A", emptyMap())
            val source = sources(engine).single().member("source")
            refuseNext(engine, "clock-skew")
            assertEquals("queued", sources(engine).single().member("state").str())
            assertEquals(source, sources(engine).single().member("source"))
            assertEquals(emptyList<ImportRefusal>(), WorkoutImports(engine).refusals())
            assertEquals("ready", outbox(engine).single().member("state").str())
            assertEquals(emptyMap<String, Json>(), engine.read(scope) { reader ->
                reader.devices(WorkoutImports.journalPrefix).values.single().member("count").obj()
            })
        }
    }

    @Test fun remoteStrictRefusalIsDurableAndRetriedWithNewGestureWithoutChangingSource() {
        val server = EngineRoomFixture.server()
        engine().use { engine ->
            WorkoutImports(engine).prepare(finished())
            engine.signIn("A", emptyMap())
            pull(engine, server)
            assertEquals(listOf("session01"), EngineTraining(engine).progress().sessions.map { it.sessionId })
            val request = engine.nextPush()!!
            server.refuse(code = "session-overlap")
            val reply = server.push(request, Credential.Account("A"), 100_000)
            val source = sources(engine).single().member("source")
            val priorGesture = sources(engine).single().member("gestureId")
            engine.onPushResponse(request, SyncResponse(reply.status, reply.body), timing)
            assertEquals("session-overlap", WorkoutImports(engine).refusals().single().code)
            assertEquals(source, sources(engine).single().member("source"))
            assertEquals(emptyList<ProgressSession>(), EngineTraining(engine).progress().sessions)
            assertEquals(listOf("session01"), EngineTraining(engine).details().map { it.session.id })
            engine(engine.snapshot()).use { reopened ->
                assertEquals("session-overlap", WorkoutImports(reopened).refusals().single().code)
                assertEquals(emptyList<ProgressSession>(), EngineTraining(reopened).progress().sessions)
                WorkoutImports(reopened).retry("session01")
                assertNotEquals(priorGesture, sources(reopened).single().member("gestureId"))
                assertEquals(source, sources(reopened).single().member("source"))
                assertEquals(1, outbox(reopened).size)
            }
        }
    }

    @Test fun deletedSetResolutionRetainsItsOriginalTombstoneAndCannotReappearAfterRestart() {
        engine().use { engine ->
            WorkoutImports(engine).prepare(finished())
            val deletion = WorkoutImports(engine).deletedSets().single()
            assertEquals("session01", deletion.sessionId)
            assertEquals("deleted01", deletion.setId)
            WorkoutImports(engine).resolveDeletion(deletion.token)
            assertEquals(emptyList<ImportDeletion>(), WorkoutImports(engine).deletedSets())
            assertEquals(listOf(Json.of("deleted01")), sources(engine).single().member("source").member("deleted").arr())
            engine(engine.snapshot()).use { reopened ->
                assertEquals(emptyList<ImportDeletion>(), WorkoutImports(reopened).deletedSets())
                assertEquals(listOf(Json.of("deleted01")), sources(reopened).single().member("source").member("deleted").arr())
            }
        }
    }
}
