package works.windmill.sync.engine

import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.withLock
import org.junit.Assert.*
import org.junit.Test
import works.windmill.sync.core.*

class PullerTests {
    // §7.7, beside refusal/pull-faults.json: the traces that found the batch and 4xx faults make nothing due.
    @Test fun aPoisonNeighbourInAFailedBatchAndA429ThenA400MakeNothingDue() {
        val tree = ScopeRef("tree/b_00000001")
        val batched = PullFaults().apply { served(1) }
        assertNull(batched.failed(listOf(tree, ScopeRef("tree/b_00000009")), 503, 0))
        assertNull(batched.failed(listOf(tree, ScopeRef("tree/b_00000009")), 503, 300_000))
        val refused = PullFaults().apply { served(1) }
        assertNull(refused.failed(listOf(tree), 429, 0))
        assertNull(refused.failed(listOf(tree), 400, 300_000))
    }

    // §7.7: an acknowledged command whose write map joined board b_00000001 to b_00000002 predicted a tag in the joined board's tree that
    // no receipt stamped, so it waits for that tree's pull, which the server keeps failing.
    @Test fun aJoinedScopeWhosePullsKeepFailingIsReleasedAfterJoinedPullFaultMsAndReportedOnce() {
        val registry = Registry(Json.parse(File(System.getProperty("windmill.contract"), "sync/probe.registry.json").readBytes()))
        val events = LinkedBlockingQueue<EngineEvent>()
        val joined = ScopeRef("tree/b_00000002")
        val stamp = "5000:0:r_aaaaaaaaaaaa"
        Engine.memory(registry, clock = object : EngineClock { override fun now() = 5_000L }, actor = "r_aaaaaaaaaaaa",
            telemetry = EngineTelemetry { events.add(it) }).use { engine ->
            engine.signIn("A", mapOf("probe" to false))
            val replica = engine.activeReplica()
            engine.write { state ->
                state.meta = state.meta.with("serverEpoch" to Json.of("ep-1"))
                state.outbox.add(Entry(Json.parse("""
                    {"localId": "g9/0", "gestureId": "g9", "lineage": "A", "scope": "self/probe", "state": "acked", "commitOrder": 1,
                     "releaseAt": 0, "stamp": "$stamp", "resultSeq": 3, "resultEpoch": "ep-1",
                     "intent": {"scope": "self/probe", "n": 1, "cmd": {"name": "probe.plant", "args": {}}, "d": [], "gestureId": "g9"},
                     "writeTargets": [{"t": "board", "from": "b_00000001", "id": "b_00000002"}],
                     "predictions": [{"scope": "tree/b_00000002", "resultSeq": 4,
                       "d": [{"t": "tag", "id": "tag00001", "born": "$stamp", "life": ["alive", "$stamp"], "f": {}}]}]}
                """.trimIndent().encodeToByteArray())))
            }
            assertFalse(engine.releaseFaultedJoins(listOf(joined), 500, 1_000, replica))
            engine.lock.withLock { engine.pullFaults.served(2_000) }
            assertFalse(engine.releaseFaultedJoins(listOf(joined), 500, 1_000 + Constants.JOINED_PULL_FAULT_MS - 1, replica))
            assertEquals(listOf("g9/0"), engine.device.current().entries().map { it.id })
            assertTrue(engine.releaseFaultedJoins(listOf(joined), 500, 1_000 + Constants.JOINED_PULL_FAULT_MS, replica))
            assertEquals(emptyList<String>(), engine.device.current().entries().map { it.id })
            assertFalse(engine.releaseFaultedJoins(listOf(joined), 500, 1_000 + 2 * Constants.JOINED_PULL_FAULT_MS, replica))
            val failures = generateSequence { events.poll(2, TimeUnit.SECONDS) }.filter { it.outcome != EngineOutcome.success }.toList()
            assertEquals(listOf(EngineEvent(EngineOperation.joined, EngineOutcome.failure, "pull-fault")), failures)
        }
    }
}
