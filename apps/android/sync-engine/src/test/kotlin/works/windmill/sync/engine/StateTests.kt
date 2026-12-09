package works.windmill.sync.engine

import android.database.sqlite.SQLiteDatabase
import java.io.File
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.SQLiteMode
import works.windmill.sync.api.CommitFailure
import works.windmill.sync.core.*

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], manifest = Config.NONE)
@SQLiteMode(SQLiteMode.Mode.NATIVE)
class StateTests {
    // A transaction changes a copy of the device. One that fails, in its body or in the store, leaves the device it started from: the same
    // instance, every entry and journal record as it was, and the store holding it, so the next transaction changes it from there.
    @Test fun aFailedWriteLeavesTheDeviceItStartedFromWhateverItChanged() {
        for (store in listOf("memory", "sqlite")) engines(store) { engine, failing ->
            val before = engine.device
            val held = before.json()
            assertEquals(device(), held)
            assertEquals(held, engine.store.metadata())
            assertThrows(IllegalStateException::class.java) { engine.write { replica -> changeEverything(engine, replica); error("abort") } }
            assertSame(before, engine.device)
            assertEquals(held, engine.device.json())
            assertEquals(held, engine.store.metadata())
            failing { assertEquals(CommitFailure.Kind.storeFailure, assertThrows(CommitFailure::class.java) { engine.write { changeEverything(engine, it) } }.kind) }
            assertSame(before, engine.device)
            assertEquals(held, engine.device.json())
            assertEquals(held, engine.store.metadata())
            engine.write { changeEverything(engine, it) }
            assertNotEquals(held, engine.device.json())
            assertEquals(engine.device.json(), engine.store.metadata())
        }
    }

    // Each part a transaction changes, member by member, reaches the store over the device it started from; after each the
    // store holds the device, and a reopen reads it back. A part replaced by an equal value is no change: nothing is written or published.
    @Test fun eachTransactionWritesWhatItChangedAndTheStoreHoldsTheDevice() = database { file ->
        val identities = Identities()
        open(file, identities).use { engine ->
            assertEquals(device(), engine.device.json())
            fun step(body: (ReplicaState) -> Unit) {
                engine.write { body(it) }
                assertEquals(engine.device.json(), engine.store.metadata())
            }
            step { replica -> replica.outbox.first().state = "ready"; replica.outbox.add(Entry(entry("c", 3))) }
            step { replica -> replica.outbox.removeAt(1); replica.outbox.first().json = replica.outbox.first().json.with("releaseAt" to Json.of(7_000)) }
            step { replica -> replica.cursors[tree.text] = cursor("tree"); replica.cursors.remove(scope.text); replica.known.remove("tree/b_00000001") }
            step { replica -> replica.spent[scope.text] = Json.array(spentRow("oak"), spentRow("pine")) }
            step { replica -> replica.spent[tree.text] = Json.array(spentRow("elm")); replica.spent.remove(scope.text) }
            step { replica -> replica.device["probe"] = Json.objectOf("rack" to Json.of(2), "shelf" to Json.of(3)) }
            step { replica -> replica.device.remove("probe") }
            step { replica -> replica.notices[0] = replica.notices[0].with("dismissed" to Json.of(true)); replica.notices.add(notice("notice:c/0")) }
            step { replica -> replica.journal.single().retained = false; replica.inverses.clear(); replica.cancellations.single().sourceEntries = emptyList() }
            step { replica -> replica.meta = replica.meta.with("nextN" to Json.of(4)); engine.device.meta = Json.objectOf("forkGuard" to Json.of("next")) }
            step { _ -> engine.device.replicas.add(freshReplica("rp_bound", "B")); engine.device.active = "rp_bound" }
            step { _ -> engine.store.purgeReplica("replica"); engine.device.replicas.removeIf { it.id == "replica" } }
            engine.reidentify()
            assertEquals(engine.device.json(), engine.store.metadata())
            val revision = engine.readRevision()
            step { replica -> replica.meta = Json.parse(replica.meta.jcs); engine.device.meta = Json.parse(engine.device.meta.jcs) }
            assertEquals(revision, engine.readRevision())
            val held = engine.device.json()
            engine.close()
            open(file, identities).use { reopened -> assertEquals(held, reopened.device.json()) }
        }
    }

    // A failure after a transaction is durable, here an Error a change listener throws past the engine's catch, leaves the transaction standing
    // in memory as in the store: its version moved, so the next change heard skips one, and the next write takes the commit order after it.
    @Test fun aTransactionThatFailsAfterItIsDurableStandsInMemoryAsInTheStore() = database { file ->
        val identities = Identities()
        val held = open(file, identities).use { engine ->
            val revision = engine.readRevision()
            val heard = mutableListOf<Long>()
            var failing = true
            engine.changeListeners.add { if (failing) { failing = false; throw StackOverflowError("listener") } }
            engine.changeListeners.add { heard.add(it.version) }
            assertThrows(StackOverflowError::class.java) { engine.write { it.outbox.add(Entry(entry("c", it.nextCommitOrder()))) } }
            assertEquals(engine.device.json(), engine.store.metadata())
            assertEquals(revision + 1, engine.readRevision())
            engine.write { it.outbox.add(Entry(entry("d", it.nextCommitOrder()))) }
            assertEquals(listOf("a/0" to 1L, "b/0" to 2L, "c/0" to 3L, "d/0" to 4L), engine.device.current().entries().map { it.id to it.order })
            assertEquals(engine.device.json(), engine.store.metadata())
            assertEquals(listOf(revision + 2), heard)
            engine.device.json()
        }
        open(file, identities).use { reopened -> assertEquals(held, reopened.device.json()) }
    }

    private val registry = Registry(Json.parse(File(System.getProperty("windmill.contract"), "sync/probe.registry.json").readBytes()))
    private val scope = ScopeRef.product("probe")
    private val tree = ScopeRef.tree("b_00000001")
    private val clock = object : EngineClock { override fun now() = 5_000L }
    private class Identities : IdentitySource {
        var number = 0
        override fun opaqueID() = "id${++number}"
        override fun draw(bound: Int) = 0
        override fun replicaID() = "rp_${(++number).toString(16).padStart(32, '0')}"
    }
    private fun open(file: File, identities: IdentitySource) = AndroidSqlite.open(file, registry, device(), clock, identities, "actor")
    private fun <T> database(body: (File) -> T): T {
        val file = File.createTempFile("windmill-state-", ".sqlite").also { it.delete() }
        try { return body(file) } finally { file.delete(); File(file.path + "-wal").delete(); File(file.path + "-shm").delete() }
    }
    // An engine over `store` holding `device()`, and a way to run a block whose commit fails in the store.
    private fun engines(store: String, body: (Engine, (() -> Unit) -> Unit) -> Unit) {
        if (store == "memory") return Engine.memory(registry, device(), clock, Identities(), "actor").use { engine ->
            body(engine) { block -> engine.failNextCommit(); block() }
        }
        database { file ->
            fun sql(statement: String) = SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.OPEN_READWRITE).use { it.execSQL(statement) }
            open(file, Identities()).use { engine ->
                body(engine) { block ->
                    sql("CREATE TRIGGER fail_metadata BEFORE INSERT ON device BEGIN SELECT RAISE(ABORT,'injected'); END")
                    try { block() } finally { sql("DROP TRIGGER fail_metadata") }
                }
            }
        }
    }
    // Every part of a replica and of the device changed in place, as a transaction's body may: entries and journal records among them.
    private fun changeEverything(engine: Engine, replica: ReplicaState) {
        engine.device.meta = engine.device.meta.with("forkGuard" to Json.of("changed"))
        replica.meta = replica.meta.with("nextN" to Json.of(9))
        replica.outbox.first().state = "ready"
        replica.outbox.first().json = replica.outbox.first().json.with("releaseAt" to Json.of(1))
        replica.outbox.removeAt(1)
        replica.outbox.add(Entry(entry("c", 3)))
        replica.notices[0] = replica.notices[0].with("dismissed" to Json.of(true))
        replica.cursors[scope.text] = cursor("changed")
        replica.known.clear()
        replica.spent[scope.text] = Json.array(spentRow("ash"))
        replica.staging.clear()
        replica.device["probe"] = Json.objectOf("rack" to Json.of(5))
        replica.journal.single().retained = false
        replica.journal.single().sourceEntries.single().unavailable = true
        replica.inverses.single().state = "settled"
        replica.cancellations.clear()
        engine.device.replicas.add(freshReplica("rp_next", "B"))
        engine.device.active = "rp_next"
    }
    private fun device() = Json.objectOf("meta" to Json.objectOf("forkGuard" to Json.of("guard")), "active" to Json.of("replica"), "replicas" to Json.array(
        freshReplica("replica").json().with("outbox" to Json.array(entry("a", 1), entry("b", 2)), "notices" to Json.array(notice("notice:a/0")),
            "cursors" to Json.objectOf(scope.text to cursor("product")), "known" to Json.objectOf("tree/b_00000001" to Json.of("not-found")),
            "spentIds" to Json.objectOf(scope.text to Json.array(spentRow("oak"))),
            "staging" to Json.objectOf(tree.text to Json.objectOf("digest" to Json.of(ScopeDigest.ZERO.hex))),
            "device" to Json.objectOf("probe" to Json.objectOf("rack" to Json.of(1))),
            "journal" to Json.array(act("a")), "inverses" to Json.array(request("r1")), "cancellations" to Json.array(cancellation("c1")))))
    private fun entry(id: String, order: Long) = Json.objectOf("localId" to Json.of("$id/0"), "gestureId" to Json.of(id), "lineage" to Json.of("anon"),
        "scope" to Json.of(scope.text), "state" to Json.of("held"), "stamp" to Json.of("1:0:a"), "commitOrder" to Json.of(order), "releaseAt" to Json.of(9_000),
        "intent" to Intent(scope, deltas = listOf(Delta(RecordKey("card", RecordID("card000$id")), Lattice(Life("alive", Stamp("1:0:a")), Stamp("1:0:a"))))).json)
    private fun notice(id: String) = Json.objectOf("id" to Json.of(id), "scope" to Json.of(scope.text), "code" to Json.of("cap"),
        "at" to Json.of(1_000), "content" to Json.objectOf("d" to Json.array()))
    private fun cursor(digest: String) = Json.objectOf("cursor" to Json.Null, "digest" to Json.of(Sha256.hex(digest.encodeToByteArray())), "booted" to Json.of(false))
    private fun spentRow(id: String) = Json.objectOf("t" to Json.of("tag"), "id" to Json.of(id), "born" to Json.of("1:0:a"))
    private fun target() = Json.objectOf("scope" to Json.of(scope.text), "t" to Json.of("card"), "id" to Json.of("card0001"), "slot" to Json.objectOf("kind" to Json.of("field"), "name" to Json.of("title")))
    private fun act(id: String) = ReversibleAct(Json.objectOf("version" to Json.of(1), "actId" to Json.of(id), "retained" to Json.of(true),
        "sourceEntries" to Json.array(Json.objectOf("localId" to Json.of("$id/0"), "originScope" to Json.of(scope.text),
            "recipes" to Json.array(Json.objectOf("kind" to Json.of("fields"), "restoreCommand" to Json.of("probe.restore"), "targets" to Json.array(Json.objectOf("target" to target())))),
            "preimages" to Json.array(Json.objectOf("target" to target(), "value" to Json.of("Old"))), "attempts" to Json.array())))).json
    private fun request(id: String) = InverseRequest(Json.objectOf("version" to Json.of(1), "requestId" to Json.of(id), "sourceActId" to Json.of("a"), "inverseActId" to Json.of("i1"),
        "state" to Json.of("waiting"), "requestedAt" to Json.of(9_000), "localChanged" to Json.of(true), "slots" to Json.array(Json.objectOf("localId" to Json.of("i1/0"),
            "commitOrder" to Json.of(2), "originScope" to Json.of(scope.text),
            "recipe" to Json.objectOf("kind" to Json.of("restore"), "command" to Json.of("probe.restore"),
                "operations" to Json.array(Json.objectOf("kind" to Json.of("field"), "target" to target(), "before" to Json.of("Old")))), "state" to Json.of("waiting"))))).json
    private fun cancellation(id: String) = CancellationReceipt(Json.objectOf("version" to Json.of(1), "inverseActId" to Json.of(id), "cancelledActId" to Json.of("z"),
        "units" to Json.array(Json.objectOf("kind" to Json.of("field"), "ownerLocalId" to Json.of("z/0"), "target" to target(), "redoValue" to Json.of("New"),
            "restored" to Json.objectOf("kind" to Json.of("accepted"), "epoch" to Json.Null, "version" to Json.objectOf("kind" to Json.of("stamp"), "stamp" to Json.of("1:0:a"))))))).json
}
