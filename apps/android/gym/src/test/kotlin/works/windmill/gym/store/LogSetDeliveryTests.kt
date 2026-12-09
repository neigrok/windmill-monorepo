package works.windmill.gym.store

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.gym.presentation.Blocker
import works.windmill.gym.presentation.LogSetAcceptance
import works.windmill.gym.presentation.LogSetCommand
import works.windmill.gym.presentation.SetFix
import works.windmill.gym.presentation.TrainingSet
import works.windmill.sync.modelserver.ModelServer
import works.windmill.sync.engine.Reply
import works.windmill.sync.engine.SessionTokens
import works.windmill.sync.engine.SyncRuntime
import works.windmill.sync.engine.SyncTransport
import works.windmill.sync.api.Change
import works.windmill.sync.api.CommitOutcome
import works.windmill.sync.api.Gesture
import works.windmill.sync.api.NewID
import works.windmill.sync.api.RecordID
import works.windmill.sync.core.Json
import works.windmill.sync.core.ScopeRef
import works.windmill.sync.schema.Gym
import works.windmill.gym.presentation.TargetEntry

// Log set holds nothing back: there is no way back after a log, so a set is committed to the
// account's replica the moment it is accepted, and a set that cannot reach the log is stranded at
// once rather than held on purpose.
class LogSetDeliveryTests {
    @get:Rule
    val tmp = TemporaryFolder()

    private suspend fun EngineRoomFixture.enter(server: ModelServer): String {
        select("u1"); pull(server)
        val session = startExternalWorkout()
        store.workout.choose("bench-press")
        return session.id
    }

    private suspend fun TestScope.serverRow(server: ModelServer, sessionId: String) =
        EngineRoomFixture(tmp.newFolder(), backgroundScope).use { other ->
            other.select("u1"); other.pull(server)
            other.training.session(sessionId)
        }

    @Test
    fun testTheLogSetButtonsAcceptanceIsOnTheLogWithoutWaiting() = runTest {
        EngineRoomFixture(tmp.newFolder(), backgroundScope).use { room ->
            val server = EngineRoomFixture.server()
            val sessionId = room.enter(server)
            room.store.workout.editRack(82.5, 5)
            val offer = requireNotNull(room.store.workout.notification.value?.offer)

            val accepted = room.store.workout.acceptSet(LogSetCommand(offer.key, offer.id))

            assertEquals(LogSetAcceptance.Accepted(offer.id), accepted)
            val logged = room.store.workout.sets.single()
            assertEquals(TrainingSet(offer.id, "bench-press", weightKg = 82.5, reps = 5, completedAtMs = logged.completedAtMs), logged)
            assertEquals("the replica holds the set before any push", listOf(logged), room.training.session(sessionId)!!.sets)
            assertEquals(SaveState.OnThisDevice, room.store.workout.saveState)
            room.sync(server); room.store.refreshEngine()
            assertEquals(SaveState.OnTheLog, room.store.workout.saveState)
            assertEquals(listOf(offer.id), serverRow(server, sessionId)!!.sets.map { it.id })
        }
    }

    @Test
    fun testASetTheLogCannotTakeIsStrandedTheMomentItIsLogged() = runTest {
        EngineRoomFixture(tmp.newFolder(), backgroundScope).use { room ->
            room.enter(EngineRoomFixture.server())
            val tokens = object : SessionTokens {
                override fun token(account: String) = "test"
                override fun save(account: String, token: String) {}
                override fun delete(account: String) {}
                override fun accounts() = setOf("u1")
            }
            val transport = object : SyncTransport {
                override suspend fun hello(token: String?) = Reply.Unreachable
                override suspend fun push(request: Json, token: String) = Reply.Unreachable
                override suspend fun pull(request: Json, token: String?) = Reply.Unreachable
                override suspend fun openLive(token: String) = Reply.Unreachable
            }
            SyncRuntime(room.engine, transport, tokens, "test").use { runtime ->
                runtime.connectivity(false)
                withContext(Dispatchers.IO) { withTimeout(2_000) { room.engine.status.state.first { !it.online } } }
                room.store.workout.logSet(weightKg = 82.5, reps = 5)

                assertEquals(listOf(82.5), room.store.workout.sets.map { it.weightKg })
                assertEquals(1, room.store.workout.strandedCount)
                assertEquals(SaveState.Blocked(Blocker.Offline), room.store.workout.saveState)
            }
        }
    }

    // A load past the bound is never offered, whether the rack was filled from a set an older build stored past it or the
    // lifter typed it: Log set has nothing to take, the workout stays writable, and a load inside the bound logs.
    @Test
    fun testALoadPastTheBoundIsNeverOfferedAndLeavesTheWorkoutWritable() = runTest {
        EngineRoomFixture(tmp.newFolder(), backgroundScope).use { room ->
            val sessionId = room.enter(EngineRoomFixture.server())
            assertTrue(room.engine.commit(ScopeRef(Gym.scope), Gesture(listOf(Change.create(Gym.Types.set, NewID.Given(RecordID("setPastBound01")), mapOf(
                "sessionId" to Json.of(sessionId), "exerciseId" to Json.of("bench-press"), "weightKg" to Json.of(1e300), "reps" to Json.of(8),
                "note" to Json.of(""), "completedAt" to Json.of(room.now - 1_000)))))) is CommitOutcome.Committed)
            room.store.refreshEngine()
            fun logRack() = room.store.workout.notification.value?.offer?.let { room.store.workout.acceptSet(LogSetCommand(it.key, it.id)) }

            assertEquals(1e300, room.store.workout.rack?.weightKg)
            assertNull(logRack())
            for (load in listOf(2000.01, -2000.01)) {
                room.store.workout.editRack(load, 8)
                assertNull(logRack())
            }
            assertNull(room.store.workout.workoutRefusal)
            room.store.workout.editRack(2000.0, 8)
            val offer = requireNotNull(room.store.workout.notification.value?.offer)

            assertEquals(LogSetAcceptance.Accepted(offer.id), logRack())
            assertNull(room.store.workout.workoutRefusal)
            assertEquals(listOf("setPastBound01" to 1e300, offer.id to 2000.0), room.store.workout.sets.map { it.id to it.weightKg })
        }
    }

    // A set the log's rules refuse at Log set, as a load under its movement's floor filled into the rack, is a refusal
    // in the rule's words: nothing is logged or left to recover, and the workout logs the next set.
    @Test
    fun testASetTheRulesRefuseAtLogSetIsARefusalNeverAnUnsafeWorkout() = runTest {
        EngineRoomFixture(tmp.newFolder(), backgroundScope).use { room ->
            room.enter(EngineRoomFixture.server())
            room.store.workout.choose("back-squat")
            room.store.workout.editRack(-10.0, 5)
            val under = requireNotNull(room.store.workout.notification.value?.offer)

            val refused = room.store.workout.acceptSet(LogSetCommand(under.key, under.id))

            assertEquals(LogSetAcceptance.Refused(TargetEntry.underFloor(0.0)), refused)
            assertNull(room.store.workout.workoutRefusal)
            assertEquals(emptyList<TrainingSet>(), room.store.workout.sets)
            room.store.workout.reconcileWorkoutTime()
            assertNull(room.store.workout.workoutRefusal)
            room.store.workout.editRack(0.0, 5)
            val next = requireNotNull(room.store.workout.notification.value?.offer)
            assertEquals(LogSetAcceptance.Accepted(next.id), room.store.workout.acceptSet(LogSetCommand(next.key, next.id)))
            assertEquals(listOf("back-squat" to 0.0), room.store.workout.sets.map { it.exerciseId to it.weightKg })
        }
    }

    // A correction made with no signal is in the replica at once, so a phone killed before the signal
    // comes back still owes it: the reopened phone sends the set and its correction together.
    @Test
    fun testAFixMadeOfflineSurvivesARestartAndReachesTheLog() = runTest {
        val directory = tmp.newFolder()
        val server = EngineRoomFixture.server()
        val (sessionId, setId, snapshot) = EngineRoomFixture(directory, backgroundScope).use { room ->
            val sessionId = room.enter(server)
            room.store.workout.logSet(weightKg = 82.5, reps = 5)
            val set = room.store.workout.sets.single()
            assertTrue(room.store.workout.fixSet(sessionId, set.id, SetFix(weightKg = 85.0)) is FixOutcome.Corrected)
            assertEquals(listOf(85.0), room.store.workout.sets.map { it.weightKg })
            Triple(sessionId, set.id, room.engine.snapshot())
        }
        EngineRoomFixture(directory, backgroundScope, snapshot).use { reopened ->
            reopened.selected = "u1"
            reopened.store.connect(reopened.account("u1"))
            assertEquals(listOf(85.0), reopened.store.workout.sets.map { it.weightKg })
            reopened.sync(server)
            assertEquals(listOf(setId to 85.0), serverRow(server, sessionId)!!.sets.map { it.id to it.weightKg })
        }
    }

    // A delete made with no signal leaves the phone at once and still takes the row off the log once
    // the phone reconnects, across a restart.
    @Test
    fun testADeleteMadeOfflineSurvivesARestartAndTakesTheRowOffTheLog() = runTest {
        val directory = tmp.newFolder()
        val server = EngineRoomFixture.server()
        val (sessionId, snapshot) = EngineRoomFixture(directory, backgroundScope).use { room ->
            val sessionId = room.enter(server)
            room.store.workout.logSet(weightKg = 82.5, reps = 5)
            room.store.workout.logSet(weightKg = 90.0, reps = 3)
            room.sync(server)
            val first = room.store.workout.sets.first()
            assertNull(room.store.workout.deleteSet(sessionId, first.id))
            assertEquals(listOf(90.0), room.store.workout.sets.map { it.weightKg })
            sessionId to room.engine.snapshot()
        }
        EngineRoomFixture(directory, backgroundScope, snapshot).use { reopened ->
            reopened.selected = "u1"
            reopened.store.connect(reopened.account("u1"))
            assertEquals(listOf(90.0), reopened.store.workout.sets.map { it.weightKg })
            reopened.sync(server)
            assertEquals(listOf(90.0), serverRow(server, sessionId)!!.sets.map { it.weightKg })
        }
    }
}
