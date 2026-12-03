package works.windmill.domain.testing

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import works.windmill.domain.kit.*
import works.windmill.sync.api.ActiveBinding
import works.windmill.sync.api.ReplicaChanged
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.RecordID
import works.windmill.sync.engine.signIn
import works.windmill.sync.engine.signOut
import works.windmill.sync.testing.SteppedEngine

// §9.5 over the real engine, signed in and out: a run, an act and a composed act planned under the engine's binding before a sign-in or
// a sign-out, and committed after it, are refused with the engine's `ReplicaChanged`, and nothing of them is written in the replica that
// stands now. Planned again under the binding standing, each lands.
class PlannedBindingTests {
    private fun board(id: String) = Probe.board.entity(RecordID(id))
    private fun created(id: String) = object : Action<Moment, Unit, ProbeRefusal> {
        override val scope = Probe.scope
        override val refusals = ProbeRefusals
        override fun load(read: Reader) = read.moment
        override fun decide(loaded: Moment, ids: IDSource): Decision<Unit, ProbeRefusal> =
            Decision.Write(Plan().apply { create(Valid(board(id), Probe.board, at = loaded)) }, Unit)
    }
    private fun grown(id: String) = object : ActAction<Moment, Unit, ProbeRefusal> {
        override val refusals = ProbeRefusals
        override fun load(read: ActReader) = read.moment
        override fun decide(loaded: Moment, ids: ActIDSource): ActDecision<Unit, ProbeRefusal> =
            ActDecision.Write(ActPlan(listOf(ScopedPlan(Probe.scope, Plan().apply { create(Valid(board(id), Probe.board, at = loaded)) }))), Unit)
    }

    @Test fun aWritePlannedBeforeASignInOrASignOutIsRefusedAndWritesNothing() = runBlocking { withActionContext { context ->
        val registry = probeRegistry()
        SteppedEngine(registry, Probe.start, account = null).use { phone ->
            val runner = ActionRunner(phone.replica, registry, FixedZone(0), context)
            fun boards() = runner.read(Probe.scope) { read -> read.repository(Probe.board).all(ViewMode.drawn).map { it.id.record.string } }
            fun refused(binding: ActiveBinding, id: String) {
                assertThrows(ReplicaChanged::class.java) { runner.run(created(id), binding) }
                assertThrows(ReplicaChanged::class.java) { runner.runAct(grown(id), binding) }
                assertThrows(ReplicaChanged::class.java) { runner.runComposed(listOf(grown(id)), binding) }
            }
            assertTrue(runner.run(created("b_00000001")) is Outcome.Committed)

            val anon = phone.engine.activeBinding()
            phone.engine.signIn("A", mapOf("probe" to false))
            refused(anon, "b_00000002")
            assertEquals(listOf("b_00000001"), boards())
            assertTrue(runner.runAct(grown("b_00000002"), phone.engine.activeBinding()) is ActOutcome.Committed)
            assertEquals(listOf("b_00000001", "b_00000002"), boards())

            val bound = phone.engine.activeBinding()
            phone.engine.signOut("keep")
            refused(bound, "b_00000003")
            assertEquals(emptyList<String>(), boards())
            assertTrue(runner.run(created("b_00000003"), phone.engine.activeBinding()) is Outcome.Committed)
            assertEquals(listOf("b_00000003"), boards())
        }
    } }
}
