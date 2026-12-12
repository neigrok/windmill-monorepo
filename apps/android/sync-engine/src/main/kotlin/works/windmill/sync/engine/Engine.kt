package works.windmill.sync.engine

import java.security.SecureRandom
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.flow.catch
import works.windmill.sync.api.*
import works.windmill.sync.core.*
import works.windmill.sync.core.Command
import works.windmill.sync.core.RecordID

interface EngineClock {
    fun now(): Long
    fun reading() = ClockReading(now(), System.nanoTime() / 1_000_000, ProcessClock.boot)
}
internal object ProcessClock { val boot = java.util.UUID.randomUUID().toString() }
class EngineCrash : RuntimeException("simulated-process-death")
// A product's push-result hook (`DeviceHooks`: `intentResultWrites`, `rewriteValue`, `renameKey`, `mergeRow`) that threw inside the
// transaction applying a result, or answered what the engine cannot apply (a key the product declares no row for): the transaction rolls
// back, the push goes again after a backoff, and the failure reports as `hook`, never as the push's failure (§7.4).
class ProductHookFailure(cause: Throwable) : RuntimeException("product-hook", cause)
// The mark a filed failure carries. Coroutines copy a failure that crosses an `await`, with the original as the copy's cause, so the
// mark is looked for along the causes.
private object FiledMark : RuntimeException("filed")
internal val Throwable.filed: Boolean get() = generateSequence(this) { it.cause }.take(16).any { link -> link.suppressed.any { it === FiledMark } }
internal inline fun <T> productHook(hook: () -> T): T = try { hook() } catch (failure: Exception) { throw ProductHookFailure(failure) }
// §7.12: `activeReplica()` answers `replica` where it answered `previous`.
data class ActiveReplicaChange(val previous: String?, val replica: String)
interface IdentitySource {
    fun opaqueID(): String
    fun draw(bound: Int): Int
    fun replicaID() = "rp_" + buildString { repeat(32) { append("0123456789abcdef"[draw(16)]) } }
    fun actorID() = "r_" + buildString { repeat(12) { append("0123456789abcdef"[draw(16)]) } }
    fun forkGuard() = opaqueID()
}

data class WriterTiming(val operation: EngineOperation, val queueMs: Double, val heldMs: Double, val outcome: Outcome) {
    enum class Outcome { success, failure }
}
// Runs after writer release; observation is outside the measured hold and exceptions cannot fail the write.
fun interface WriterObserver { fun record(timing: WriterTiming) }

class Engine internal constructor(val registry: Registry, internal val store: EngineStore,
    internal val clock: EngineClock, internal val identities: IdentitySource, var actor: String,
    internal val pushMaxBytes: Int = Constants.PUSH_MAX_BYTES, telemetry: EngineTelemetry = NoEngineTelemetry,
    internal val deviceHooks: DeviceHooks = DeviceHooks.none,
    private val writerObserver: WriterObserver? = null,
    internal val effectMaxBytes: Int = Constants.EFFECT_MAX_BYTES) : Replica, AutoCloseable {
    init { require(effectMaxBytes in 1..Constants.EFFECT_MAX_BYTES) }
    internal val lock = ReentrantLock(true)
    internal var device = DeviceState(store.metadata()).also { device -> device.replicas.forEach { replica -> replica.staging.replaceAll { _, stage -> stage.with("rows" to null) } } }
    // The answer `activeReplica()` gives, published as each transaction turns durable: the Main thread asks it, and no transaction may hold that thread up.
    @Volatile private var activeNow = device.active
    internal val ended = mutableListOf<Json>()
    @Volatile internal var closed = false
    private var writing = false
    private var crashCountdown: Int? = null
    internal val changedScopes = mutableSetOf<ScopeRef>()
    internal val changedRows = mutableSetOf<Pair<ScopeRef, RecordKey>>()
    internal var selectedScopes: Set<ScopeRef>? = null
    internal var openedScopes: Set<ScopeRef> = emptySet()
    // Each replica's seat key, by its id: the store keys a replica by its id alone, which a re-identify changes (§7.11), so the seat
    // a binding names is kept here and moves with the id.
    private var seats: Map<String, Long> = emptyMap()
    private var nextSeat = 0L
    private val instance = instances.incrementAndGet()
    internal val events = mutableListOf<Json>()
    internal val diagnostics = mutableListOf<Json>()
    internal val doubts = Doubts()
    internal val pullFaults = PullFaults()
    // What the status shows that the store does not hold: the network, an upgrade the server requires, and how each replica's scopes' last failed push ended.
    internal var networkOnline = true
    internal var networkUpgradeRequired = false
    // §2.4 Product rails: why a hello stopped the whole store, or null; held in memory alone, as an upgrade the server requires is.
    @Volatile var compositionStop: HelloStop? = null
        internal set
    internal val pushFailures = mutableMapOf<String, Map<ScopeRef, PushFailure>>()
    internal fun networkStatus(online: Boolean = networkOnline, upgradeRequired: Boolean = networkUpgradeRequired) = lock.withLock {
        networkOnline = online; networkUpgradeRequired = upgradeRequired
        publishStatus()
    }
    // A push's end for each scope it named, while its replica lives: a failure holds the scope back, and none clears it.
    internal fun recordPushFailure(request: Json, failure: PushFailure?) = lock.withLock {
        pushFailures.keys.retainAll(device.replicas.map { it.id }.toSet())
        val replica = request.member("replica").str()
        if (device.replicas.none { it.id == replica }) return@withLock
        val scopes = request.member("intents").arr().map { ScopeRef(it.member("scope")) }.toSet()
        val before = pushFailures[replica].orEmpty()
        val after = if (failure == null) before - scopes else before + scopes.associateWith { failure }
        if (after == before) return@withLock
        if (after.isEmpty()) pushFailures.remove(replica) else pushFailures[replica] = after
        publishStatus()
    }
    private fun publishStatus() {
        if (closed) return
        version++; publish(Invalidation(version, emptySet(), operation = EngineOperation.sync,
            replica = device.current().id, account = device.current().account))
    }
    internal val observation by lazy { ObservationHub(this) }
    internal val writerSlices = WriterSlices()
    fun records(scope: ScopeRef, type: String, field: String? = null, id: RecordID? = null, mode: ViewMode = ViewMode.drawn) = observation.records(scope, type, field, id, mode)
    fun notices(product: String) = observation.notices(product)
    // engine.md §7.6: one product's notices read once, as `notices(product)` observes them.
    fun readNotices(product: String): NoticesView.Read = lock.withLock { ensureOpen(); observation.readNotices(product) }
    val offers get() = observation.undoOffers
    val status get() = observation.status
    fun events(): List<Json> = lock.withLock { events.toList() }
    fun diagnostics(): List<Json> = lock.withLock { diagnostics.toList() }
    fun activeReplica(): String {
        ensureOpen()
        return activeNow ?: throw IllegalStateException("no-active-replica")
    }
    // §7.12 the seat a multi-step write is planned under, handed back to `commit(scope, planned, body)` or `commitAct(…, planned)`.
    fun activeBinding(): ActiveBinding = lock.withLock { ensureOpen(); bindingOf(device.current()) }
    internal fun bindingOf(replica: ReplicaState): ActiveBinding =
        ActiveBinding(instance, seats[replica.id] ?: nextSeat++.also { seats = seats + (replica.id to it) }, replica.account)
    internal fun renameSeat(previous: String, id: String) { seats[previous]?.let { seats = seats - previous + (id to it) } }
    internal fun checkBinding(replica: ReplicaState, planned: ActiveBinding?) { if (planned != null && bindingOf(replica) != planned) throw ReplicaChanged() }
    // A sign-in this process has asked its decision of (§7.10): what it counted must hold still until it is answered. One a lost hello or an earlier process left asks nothing yet, and counts again when it does.
    fun signInAsking(): Boolean { ensureOpen(); return decisionAsked }
    @Volatile internal var decisionAsked = false
    // The keys under `prefix` of a product's device rows, across every retained replica.
    fun retainedDeviceKeys(product: String, prefix: String): Set<String> = lock.withLock {
        ensureOpen()
        device.replicas.flatMap { replica -> replica.device[product]?.obj()?.keys.orEmpty().filter { it.startsWith(prefix) } }.toSet()
    }
    fun readRevision(): Long { ensureOpen(); return version }
    fun revisions(): Flow<Long> = flow {
        var delivered = readRevision()
        emit(delivered)
        changes.takeWhile { it.version != Long.MIN_VALUE }.collect { change ->
            if (change.version > delivered) { delivered = change.version; emit(delivered) }
        }
    }
    internal fun diagnostic(event: Json) { diagnostics.add(event) }
    internal data class Invalidation(val version: Long, val records: Set<Pair<ScopeRef, RecordKey>>, val full: Boolean = false, val scopes: Set<ScopeRef> = emptySet(), val firstPullScopes: Set<ScopeRef> = emptySet(), val operation: EngineOperation = EngineOperation.commit,
        val replica: String? = null, val account: String? = null)
    internal val changes = MutableSharedFlow<Invalidation>(replay = 1, extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    // Hear each change under the lock, as the write that made it turns durable and before any collector of `changes` can, so what a change starts over lands as it is made. A listener must not block; one that throws is filed as `sync`, and the change still reaches the next listener and the collectors, its write durable.
    internal val changeListeners = CopyOnWriteArrayList<(Invalidation) -> Unit>()
    private fun publish(change: Invalidation) {
        for (listener in changeListeners) try { listener(change) } catch (_: Exception) { report(EngineOperation.sync, EngineOutcome.failure) }
        changes.tryEmit(change)
    }
    // A null closes the collectors. A collector hears what commits after it subscribes; §7.12 holds no change for one that was not there.
    private val replicaChanges = MutableSharedFlow<ActiveReplicaChange?>(extraBufferCapacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    private val replicaRebinds = MutableSharedFlow<String?>(extraBufferCapacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    // Every change of the active replica, once and in order, after the transaction that made it is durable; it ends when the engine closes.
    fun activeReplicaChanges(): Flow<ActiveReplicaChange> = replicaChanges.takeWhile { it != null }.filterNotNull()
    // Every sign-in that rebinds the active replica: its id stands, so `activeReplicaChanges` says nothing, and its seat has changed (§7.12). The same delivery, the same end.
    fun activeReplicaRebinds(): Flow<String> = replicaRebinds.takeWhile { it != null }.filterNotNull()
    private val telemetry = TelemetryQueue(telemetry)
    // The answer `readRevision()` gives. The Main thread asks it, and no read or transaction may hold that thread up; it moves under the lock, once the transaction it names is durable.
    @Volatile internal var version = 0L
    override fun physNow(): Long = lock.withLock { ensureOpen(); now(device.current()) }
    internal fun now(replica: ReplicaState) = clock.now() + replica.meta.member("serverOffsetMs").long()
    internal fun opaqueID() = identities.opaqueID()
    internal fun draw(bound: Int) = identities.draw(bound)
    internal fun report(operation: EngineOperation, outcome: EngineOutcome, code: String? = null, count: Int? = null) = telemetry.offer(operation, outcome, code, count = count)
    // Files `failure` as `operation`'s fault and marks it filed, so whoever catches it later, or a copy of it, files nothing more.
    internal fun fileFailure(failure: Throwable, operation: EngineOperation, code: String? = null): Throwable {
        telemetry.offer(operation, EngineOutcome.failure, code)
        failure.addSuppressed(FiledMark)
        return failure
    }
    internal fun ensureOpen() { if (closed) throw CommitFailure(CommitFailure.Kind.notWritable, "closed") }
    internal fun <T> write(operation: EngineOperation = EngineOperation.commit, body: (ReplicaState) -> T): T {
        val queued = writerObserver?.let { System.nanoTime() }
        var acquired: Long? = null
        var completed: Long? = null
        var writerOutcome = WriterTiming.Outcome.failure
        try {
            return lock.withLock {
                ensureOpen()
                if (writing) throw CommitFailure.malformed("nested-commit")
                acquired = queued?.let { System.nanoTime() }
                val before = device
                val endedBefore = ended.size
                val eventsBefore = events.size
                val diagnosticsBefore = diagnostics.size
                val actorBefore = actor
                val scopesBefore = selectedScopes
                val openedBefore = openedScopes
                val seatsBefore = seats
                changedRows.clear(); changedScopes.clear()
                device = device.copy()
                writing = true
                var durable = false
                lateinit var change: DeviceChange
                try {
                    val result = store.transaction { body(device.current()).also {
                        change = DeviceChange(before, device)
                        if (!change.isEmpty) store.metadata(change)
                    } }
                    durable = true
                    crashCountdown?.let { left ->
                        crashCountdown = if (left == 1) null else left - 1
                        if (left == 1) throw EngineCrash()
                    }
                    activeNow = device.active
                    val modified = change.entries()
                    val activeChanged = before.active != device.active
                    val oldCursors = before.replicas.firstOrNull { it.id == before.active }?.cursors.orEmpty()
                    val newCursors = device.current().cursors
                    val cursorScopes = (oldCursors.keys + newCursors.keys).filter { oldCursors[it] != newCursors[it] }.map(::ScopeRef).toSet()
                    val changed = !change.isEmpty || changedRows.isNotEmpty() || changedScopes.isNotEmpty() || scopesBefore != selectedScopes || openedBefore != openedScopes
                    if (changed) {
                        version++
                        publish(Invalidation(version, modified.flatMap { entry -> entry.effects.flatMap { effect -> effect.deltas.map { effect.scope to it.key } } }.toSet() + changedRows,
                            activeChanged || operation == EngineOperation.lifecycle || operation == EngineOperation.subscription, scopes = changedScopes.toSet(), firstPullScopes = cursorScopes, operation = operation,
                            replica = device.current().id, account = device.current().account))
                    }
                    events.drop(eventsBefore).filter { it.member("event").str() == "activeReplicaChanged" }.forEach { change ->
                        replicaChanges.tryEmit(ActiveReplicaChange(change.member("previous").orNull()?.str(), change.member("replica").str()))
                    }
                    if (before.active == device.active && before.current().account != device.current().account) replicaRebinds.tryEmit(device.current().id)
                    val outcome = (result as? Pair<*, *>)?.first as? CommitOutcome
                    if (changed || outcome is CommitOutcome.Refused) telemetry.offer(operation,
                        if (outcome is CommitOutcome.Refused) EngineOutcome.refused else EngineOutcome.success, (outcome as? CommitOutcome.Refused)?.code?.text)
                    diagnostics.drop(diagnosticsBefore).forEach { report(EngineOperation.sync, EngineOutcome.failure, it["event"]?.str()) }
                    for (trace in listOf(ended, events, diagnostics)) if (trace.size > 1_024) trace.subList(0, trace.size - 1_024).clear()
                    writerOutcome = WriterTiming.Outcome.success
                    result
                } catch (failure: Throwable) {
                    // The transaction is durable. Reopening its snapshot must see it, even when the process dies before publication.
                    if (failure is EngineCrash && durable) throw failure
                    // Memory stays what the store holds: a failure after the commit keeps what it committed, one before returns to the device it started from.
                    if (!durable) {
                        device = before
                        actor = actorBefore
                        selectedScopes = scopesBefore
                        openedScopes = openedBefore
                        seats = seatsBefore
                        while (events.size > eventsBefore) events.removeAt(events.lastIndex)
                        while (diagnostics.size > diagnosticsBefore) diagnostics.removeAt(diagnostics.lastIndex)
                        while (ended.size > endedBefore) ended.removeAt(ended.lastIndex)
                    }
                    if (failure is StoreFailure) throw fileFailure(CommitFailure(CommitFailure.Kind.storeFailure, "transaction"), EngineOperation.storage, "store-failure")
                    if (failure is ReplicaChanged) telemetry.offer(operation, EngineOutcome.refused, CommitFailure.Kind.notWritable.wire)
                    else if (failure is ProductHookFailure) fileFailure(failure, EngineOperation.hook)
                    else if (failure !is ActRefusal && failure !is ActBodyError) fileFailure(failure, operation, (failure as? CommitFailure)?.kind?.wire)
                    throw failure
                } finally {
                    writing = false
                    completed = queued?.let { System.nanoTime() }
                }
            }
        } finally {
            val began = acquired
            if (writerObserver != null && queued != null && began != null) {
                try { writerObserver.record(WriterTiming(operation, (began - queued) / 1_000_000.0,
                    ((completed ?: System.nanoTime()) - began) / 1_000_000.0, writerOutcome)) }
                catch (_: Exception) { /* Diagnostic observers cannot change a write's result. */ }
            }
        }
    }
    // A write `planned` under `activeBinding()` across suspensions outside the transaction: a binding that no longer stands throws
    // `ReplicaChanged` before `body` runs, and nothing is written (§7.1 Ordered local acts, §7.12).
    override fun <T> commit(scope: ScopeRef, planned: ActiveBinding?, body: (CommitContext) -> Pair<Gesture?, T>): Pair<CommitOutcome?, T> = write { replica ->
        checkBinding(replica, planned)
        if (replica.state !in setOf("anon", "bound")) throw CommitFailure(CommitFailure.Kind.notWritable, replica.state)
        val context = Reader(replica, scope, now(replica))
        val (gesture, value) = try { body(context).also { context.finish() } } finally { context.end() }
        val result = gesture?.let {
            try { commitGesture(replica, scope, it, context.now) }
            catch (_: IllegalArgumentException) { throw CommitFailure.malformed("invalid-value") }
        }
        result to value
    }
    // An act `planned` under `activeBinding()`: a binding that no longer stands throws `ReplicaChanged` before `prepare` runs.
    override fun <T> commitAct(prepare: (ActContext) -> Pair<ActRequest?, T>, segment: (T, Int, CommitContext) -> Gesture,
        planned: ActiveBinding?): Pair<ActCommitOutcome?, T> = commitActTransaction(prepare, segment, planned)
    override fun <T> read(scope: ScopeRef, body: (ScopeReader) -> T): T = lock.withLock {
        ensureOpen()
        val reader = Reader(device.current(), scope, now(device.current()))
        try { store.read { body(reader) } }
        catch (_: StoreFailure) { throw fileFailure(CommitFailure(CommitFailure.Kind.storeFailure, "read"), EngineOperation.read, "store-failure") }
        finally { reader.end() }
    }
    // Refused source remains durable after its notice is dismissed, even without a drawn record.
    fun retainsRecord(scope: ScopeRef, key: RecordKey): Boolean = read(scope) { reader ->
        fun carries(content: Json): Boolean = content.items("d").any { it.recordKey == key } ||
            content.items("dependents").any(::carries)
        reader.drawn(key.type, key.id) != null || device.current().readableNotices(registry).any {
            it.scope == scope && carries(it.json.member("content"))
        } || device.current().spentId(scope, key) != null
    }
    override fun mintID(type: String): RecordID = lock.withLock {
        ensureOpen(); RecordID((registry.type(type)?.mint ?: throw CommitFailure.malformed("not-minted")).id(::draw))
    }
    override fun cancelHeld(gestureId: String): Boolean = write(EngineOperation.undo) { replica ->
        val entries = replica.entries().filter { it.gestureId == gestureId }
        if (entries.isEmpty() || entries.any { it.state != "held" }) return@write false
        undoHeld(replica, entries)
        true
    }
    // A wholly held gesture never reached the server: its entries end undone, their dependents folded silently, and the device rows an act's
    // Undo names go back with it (§7.3 Device rows); a cancel through requestInverse has put them back already, which leaves none here.
    internal fun undoHeld(replica: ReplicaState, entries: List<Entry>) {
        replica.journal.firstOrNull { it.actId == entries.first().gestureId }?.let { replica.putBackRows(it.local) }
        val folded = silentFold(replica, entries)
        entries.forEach { replica.move(it, "undo", ended) }
        applySilentFold(replica, folded)
        replica.settleEnded("undone")
    }
    // `slots`, by source ordinal, replaces the stored recipes whole (a product's Redo).
    override fun requestInverse(actId: String, slots: List<UndoSegment>?): InverseResult = write(EngineOperation.undo) { replica ->
        if (replica.state !in setOf("anon", "bound")) throw CommitFailure(CommitFailure.Kind.notWritable, replica.state)
        requestInverse(replica, actId, slots)
    }
    override fun readInverseResult(requestId: String): InverseResult = lock.withLock { ensureOpen(); device.current().readInverseResult(requestId) }
    // Its journal record and values go once no unsettled inverse request reads them.
    override fun releaseReversibleAct(actId: String): Boolean = write(EngineOperation.undo) { it.releaseReversibleAct(actId) }
    // A gesture id no entry, notice or journal record of the device carries yet.
    internal fun freshGestureId(): String = generateSequence { opaqueID() }.first { !device.carriesGesture(it) }
    // D-17: true iff the active replica holds the notice. One it does not hold, or holds but cannot decode, is left alone: false,
    // nothing written or thrown.
    override fun dismissNotice(id: String): Boolean = write(EngineOperation.dismiss) { replica ->
        val at = replica.notices.indexOfFirst { StoredNotice.decode(it, registry)?.id == id }
        if (at < 0) return@write false
        replica.notices[at] = replica.notices[at].with("dismissed" to Json.of(true))
        true
    }
    fun releaseHeld(all: Boolean = false): List<String> = write(EngineOperation.release) { replica ->
        val due = replica.entries().filter { it.state == "held" && (all || it.json.member("releaseAt").long() <= clock.now()) }
        due.forEach { replica.move(it, "release", ended) }; due.map { it.id }
    }
    fun release(localId: String): Boolean = write(EngineOperation.release) { replica ->
        val entry = replica.entries().firstOrNull { it.id == localId && it.state == "held" } ?: return@write false
        replica.move(entry, "release", ended); true
    }
    fun undoOffers(): List<UndoOffer> = lock.withLock {
        ensureOpen()
        device.current().entries().groupBy { it.gestureId }.values.filter { entries ->
            entries.all { it.state == "held" } && entries.first().json.member("releaseAt").long() > clock.now()
        }.map { entries -> entries.first().let { UndoOffer(it.gestureId, it.scope, it.json.member("releaseAt").long()) } }
    }
    fun observe(scope: ScopeRef, type: String, field: String? = null, id: RecordID? = null, mode: ViewMode = ViewMode.drawn): Flow<List<Record>> = flow {
        require((field == null) == (id == null))
        suspend fun snapshot(): Pair<Long, List<Record>> = withContext(Dispatchers.IO) { lock.withLock {
            ensureOpen(); version to Reader(device.current(), scope, now(device.current())).list(type, mode, field, id)
        } }
        val initial = snapshot()
        var delivered = initial.first
        val records = initial.second.associateBy { RecordKey(it.type, it.id) }.toMutableMap()
        emit(initial.second)
        changes.takeWhile { it.version != Long.MIN_VALUE }.collect { changed ->
            if (changed.version <= delivered) return@collect
            if (changed.full || changed.version != delivered + 1) {
                val next = snapshot(); records.clear(); records.putAll(next.second.associateBy { RecordKey(it.type, it.id) }); delivered = next.first
                emit(next.second); return@collect
            }
            delivered = changed.version
            val affected = changed.records.filter { it.first == scope && it.second.type == type }.map { it.second }
            if (affected.isEmpty()) return@collect
            withContext(Dispatchers.IO) { lock.withLock {
                ensureOpen()
                for (key in affected) {
                    val row = view(device.current(), scope, key, mode)
                    if (row == null || !row.isVisible || field != null && row.values[field] != id?.json) records.remove(key) else records[key] = row
                }
            } }
            emit(records.toSortedMap().values.toList())
        }
    }.catch { failure ->
        if (failure !is CommitFailure || failure.kind != CommitFailure.Kind.notWritable || lock.withLock { !closed }) throw failure
    }
    internal fun outboxDeltas(replica: ReplicaState, scope: ScopeRef, key: RecordKey): List<OutboxDelta> =
        replica.entries().flatMap { entry -> entry.activeDeltas(scope).filter { it.key == key }.map { OutboxDelta(entry, it) } }
    internal fun sources(replica: ReplicaState, scope: ScopeRef, key: RecordKey) = RecordSources(key, store.row(replica.id, scope, key), outboxDeltas(replica, scope, key))
    // A scope's records, those of `type` given one, in key order, each with what its views join: one read of the stored rows and one pass
    // over the outbox, its deltas grouped by record. With `field` and `id`, the stored records are those whose `field` references `id`, and
    // the outbox gives every record of `type`, which a view of the reference filters: a record only the outbox names there may hold a row
    // that points elsewhere, so that row is read by its key, as a view of one record reads it.
    internal fun sources(replica: ReplicaState, scope: ScopeRef, type: String? = null, field: String? = null, id: RecordID? = null): List<RecordSources> {
        val matching = if (type != null && field != null && id != null) store.matching(replica.id, scope, type, field, id) else null
        val rows = matching ?: store.rows(replica.id, scope, type)
        // A record by its type and its id's JCS, taken once: what groups its deltas, finds its row and orders it as RecordKey orders.
        val outbox = LinkedHashMap<Pair<String, String>, MutableList<OutboxDelta>>()
        for (entry in replica.entries()) for (delta in entry.activeDeltas(scope)) if (type == null || delta.key.type == type)
            outbox.getOrPut(delta.key.type to delta.key.id.text) { mutableListOf() }.add(OutboxDelta(entry, delta))
        if (outbox.isEmpty()) return rows.map { RecordSources(it.key, it, emptyList()) }
        val records = rows.map { row -> (row.key.type to row.key.id.text).let { name -> name to RecordSources(row.key, row, outbox.remove(name).orEmpty()) } } +
            outbox.map { (name, deltas) -> deltas.first().delta.key.let { key -> name to RecordSources(key, matching?.let { store.row(replica.id, scope, key) }, deltas) } }
        return records.sortedWith { (a, _), (b, _) -> if (a.first == b.first) compareBytes(a.second, b.second) else compareBytes(a.first, b.first) }.map { it.second }
    }
    internal fun view(replica: ReplicaState, scope: ScopeRef, key: RecordKey, mode: ViewMode, gone: Set<Delta> = emptySet()) =
        view(sources(replica, scope, key), mode, gone)
    // A pending delta draws with only the fields and texts its type declares (§7.6): one a write queued under another registry holds is never
    // drawn, so it never meets the one a confirmed row keeps.
    internal fun view(record: RecordSources, mode: ViewMode, gone: Set<Delta> = emptySet()): Record? {
        val (key, row) = record
        var lattice = row?.lattice ?: Lattice()
        val texts = row?.texts?.mapValues { TextValueState(it.value.text, it.value.merged, false) }?.toMutableMap() ?: mutableMapOf()
        val serials = row?.serials?.toMutableMap() ?: mutableMapOf()
        var exists = row != null
        var pending = false; var held = false
        for ((entry, written) in record.outbox) {
            if (written in gone) continue
            held = held || entry.state == "held"
            if (entry.state == "held" && mode == ViewMode.stored) continue
            exists = true; pending = true
            val delta = written.declaredIn(registry)
            lattice = Join.record(registry.type(key.type), lattice, delta.lattice)
            for ((name, text) in delta.texts) texts[name] = TextValueState(text.text, false, true)
            serials.putAll(delta.serials)
        }
        if (!exists) return null
        return Record(key.type, key.id, lattice.life, lattice.born, lattice.fields.mapValues { it.value.value },
            texts.mapValues { TextValue(it.value.text, it.value.merged, it.value.pending) }, serials, row?.rc, row?.ru,
            isVisible(registry.type(key.type), lattice, texts), pending, held)
    }
    internal fun latticeView(replica: ReplicaState, scope: ScopeRef, key: RecordKey, mode: ViewMode, gone: Set<Delta> = emptySet()) =
        latticeView(sources(replica, scope, key), mode, gone)
    internal fun latticeView(record: RecordSources, mode: ViewMode, gone: Set<Delta> = emptySet()): Lattice? {
        var lattice = record.row?.lattice
        for ((entry, delta) in record.outbox) if ((mode == ViewMode.drawn || entry.state != "held") && delta !in gone)
            lattice = Join.record(registry.type(record.key.type), lattice ?: Lattice(), delta.declaredIn(registry).lattice)
        return lattice
    }
    // `minted` holds the identities already drawn in its scope, which an act's reservations share across its readers.
    internal inner class Reader(private val replicaState: ReplicaState, private val scope: ScopeRef, override val now: Long,
        private val minted: MutableSet<RecordID> = mutableSetOf()) : CommitContext {
        private var open = true
        var failure: Exception? = null
            private set
        init { if (registry.scopeKind(scope) == null) throw CommitFailure.malformed("scope") }
        fun end() { open = false }
        fun finish() { failure?.let { throw it } }
        private fun <T> checked(body: () -> T): T = try {
            if (!open) throw CommitFailure.malformed("reader-ended")
            body()
        } catch (error: Exception) { if (failure == null) failure = error; throw error }
        private fun lives(type: String) { if (!registry.lives(type, scope)) throw CommitFailure.malformed("scope-type") }
        override val replica get() = replicaState.id
        override val actor get() = this@Engine.actor
        override val isAnonymous get() = replicaState.state == "anon"
        override fun drawn(type: String, id: RecordID) = checked { lives(type); view(replicaState, scope, RecordKey(type, id), ViewMode.drawn) }
        override fun stored(type: String, id: RecordID) = checked { lives(type); view(replicaState, scope, RecordKey(type, id), ViewMode.stored) }
        override fun drawn(type: String) = list(type, ViewMode.drawn)
        override fun stored(type: String) = list(type, ViewMode.stored)
        override fun drawn(type: String, field: String, id: RecordID) = list(type, ViewMode.drawn, field, id)
        override fun stored(type: String, field: String, id: RecordID) = list(type, ViewMode.stored, field, id)
        override fun spentBorn(type: String, id: RecordID): Stamp? = checked { lives(type); replicaState.spentBorn(scope, RecordKey(type, id)) }
        fun list(type: String, mode: ViewMode, field: String? = null, id: RecordID? = null): List<Record> = checked {
            lives(type)
            if (field != null && registry.type(type)?.fields?.get(field)?.ref == null) throw CommitFailure.malformed("reference-field")
            sources(replicaState, scope, type, field, id).mapNotNull { view(it, mode) }.filter { it.isVisible && (field == null || it.values[field] == id?.json) }
        }
        override fun confirmed(type: String, id: RecordID): Record? = checked {
            lives(type)
            val row = store.row(replica, scope, RecordKey(type, id)) ?: return@checked null
            Record(type, id, row.lattice.life, row.lattice.born, row.lattice.fields.mapValues { it.value.value },
                row.texts.mapValues { TextValue(it.value.text, it.value.merged, false) }, row.serials, row.rc, row.ru,
                isVisible(registry.type(type), row.lattice, row.texts.mapValues { TextValueState(it.value.text, it.value.merged, false) }), false, false)
        }
        override fun device(key: String): Json? = checked { registry.product(scope)?.let { replicaState.device[it]?.get(key) } }
        override fun devices(prefix: String): Map<String, Json> = checked { registry.product(scope)?.let { replicaState.device[it]?.obj()?.filterKeys { key -> key.startsWith(prefix) } }.orEmpty() }
        override fun firstPullComplete() = checked { scope.text in replicaState.known || scope !in (selectedScopes ?: subscriptionsOf(replicaState)) || replicaState.cursors[scope.text]?.flag("booted") == true }
        override fun serverSchema(): Long? = checked { if (isAnonymous) null else replicaState.meta["serverSchema"]?.long() }
        override fun checkpoint(): ScopeCheckpoint = checked {
            val state = replicaState.cursors[scope.text]
            val cursor = state?.get("cursor")?.orNull()?.str()?.let { WireCursor.decode(it) }
            val epoch = replicaState.meta.member("serverEpoch").orNull()?.str()
            val clean = cursor?.epoch == epoch && state != null && !state.flag("behind") && state["digestStop"] == null && !state.flag("mismatchReset") && scope.text !in replicaState.staging
            ScopeCheckpoint(epoch, if (clean && cursor?.mode == "live") cursor.seq - if (cursor.key == null) 0 else 1 else null)
        }
        override fun commands() = checked { replicaState.entries().filter { it.scope == scope && it.intent.command != null }
            .map { QueuedCommand(it.gestureId, it.intent.command!!, isAnonymous && it.state in setOf("held", "ready") && it.intent.n == null) } }
        override fun opaqueID() = checked { this@Engine.opaqueID() }
        override fun mintID(type: String): RecordID = checked {
            lives(type)
            val mint = registry.type(type)?.mint ?: throw CommitFailure.malformed("not-minted")
            var id: RecordID
            do { id = RecordID(mint.id(::draw)) } while (id in minted || view(replicaState, scope, RecordKey(type, id), ViewMode.drawn) != null || replicaState.spentId(scope, RecordKey(type, id)) != null)
            minted.add(id)
            id
        }
    }
    fun snapshot(): Json = lock.withLock {
        ensureOpen()
        device.json().with("replicas" to Json.Arr(device.replicas.sortedBy { it.id }.map { replica ->
            val scopes = store.scopes(replica.id).sorted().mapNotNull { scope ->
                store.rows(replica.id, scope).takeIf { it.isNotEmpty() }?.let { scope.text to Json.Arr(it.map(Row::json)) }
            }
            replica.json().with("confirmed" to scopes.takeIf { it.isNotEmpty() }?.let { Json.Obj(it) }, "staging" to replica.staging.takeIf { it.isNotEmpty() }?.let { staged -> Json.Obj(staged.map { (scope, stage) -> scope to stage.with("rows" to Json.Arr(store.stagingRows(replica.id, ScopeRef(scope)).map(Row::json))) }) })
        }))
    }
    fun materialized(scope: ScopeRef, mode: ViewMode): Json = lock.withLock {
        ensureOpen()
        val records = viewRecords(device.current(), scope, mode).values
        Json.objectOf("records" to Json.Arr(records.map { it.first }), "visible" to Json.Arr(records.filter { it.second.isVisible }.map { it.first.recordKey.json }))
    }
    // A scope's records as a view shows them, by key: each in its view form (the lattice with its stamps, texts as their text, serials)
    // beside the record a reader sees.
    internal fun viewRecords(replica: ReplicaState, scope: ScopeRef, mode: ViewMode): Map<RecordKey, Pair<Json, Record>> =
        sources(replica, scope).mapNotNull { sources ->
            val key = sources.key
            val record = view(sources, mode) ?: return@mapNotNull null
            val lattice = latticeView(sources, mode) ?: Lattice()
            key to (Json.Obj(buildList {
                add("t" to Json.of(key.type)); add("id" to key.id.json); addAll(lattice.json.obj().toList())
                if (record.texts.isNotEmpty()) add("x" to Json.Obj(record.texts.map { it.key to Json.of(it.value.text) }))
                if (record.serials.isNotEmpty()) add("v" to Json.Obj(record.serials.toList()))
            }) to record)
        }.toMap()
    fun sweepReleased(limit: Int = 128): Boolean = write(EngineOperation.storage) { store.sweepReleased(limit) }
    fun ended(): List<Json> = lock.withLock { ended.toList() }
    fun failNextCommit() = lock.withLock { (store as? MemoryStore ?: error("memory-store-required")).failNextCommit = true }
    fun crashAfterTransactions(count: Int) = lock.withLock { require(count > 0); crashCountdown = count }
    fun rowsRead(): Int = lock.withLock { (store as? MemoryStore ?: error("memory-store-required")).rowsRead }
    override fun close() = lock.withLock { if (!closed) {
        closed = true; changes.tryEmit(Invalidation(Long.MIN_VALUE, emptySet())); replicaChanges.tryEmit(null); replicaRebinds.tryEmit(null); telemetry.close(); observation.close(); store.close()
    } }
    companion object {
        // Each engine instance's number in this process, which its bindings carry.
        private val instances = java.util.concurrent.atomic.AtomicLong()
        fun memory(registry: Registry, snapshot: Json? = null, clock: EngineClock = object : EngineClock { override fun now() = System.currentTimeMillis() },
            identities: IdentitySource = object : IdentitySource {
                private val random = SecureRandom()
                override fun opaqueID() = buildString { repeat(32) { append("0123456789abcdef"[random.nextInt(16)]) } }
                override fun draw(bound: Int) = random.nextInt(bound)
            }, actor: String = "r_" + identities.opaqueID().take(12), pushMaxBytes: Int = Constants.PUSH_MAX_BYTES, telemetry: EngineTelemetry = NoEngineTelemetry,
            deviceHooks: DeviceHooks = DeviceHooks.none, writerObserver: WriterObserver? = null, effectMaxBytes: Int = Constants.EFFECT_MAX_BYTES): Engine {
            val device = snapshot ?: Json.objectOf("active" to Json.of("rp_" + buildString { repeat(32) { append("0123456789abcdef"[identities.draw(16)]) } }), "replicas" to Json.array())
            val initial = if (snapshot != null) device else device.with("replicas" to Json.array(freshReplica(device.member("active").str()).json()))
            return Engine(registry, MemoryStore(registry, initial), clock, identities, actor, pushMaxBytes, telemetry,
                deviceHooks, writerObserver, effectMaxBytes)
        }
    }
}
