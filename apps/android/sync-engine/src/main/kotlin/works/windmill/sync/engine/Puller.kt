package works.windmill.sync.engine

import kotlin.concurrent.withLock
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.*

internal fun ReplicaState.cursorOf(scope: ScopeRef) = cursors[scope.text] ?: Json.objectOf("cursor" to Json.Null, "digest" to Json.of(ScopeDigest.ZERO.hex), "booted" to Json.of(false))
internal fun Json.cursor(): WireCursor? = this["cursor"]?.orNull()?.str()?.let(WireCursor::decode)
internal fun Engine.awaitsGoverningCreate(replica: ReplicaState, scope: ScopeRef): Boolean {
    if (scope.kind !is ScopeRef.Kind.Tree && scope.kind !is ScopeRef.Kind.Overlay) return false
    val type = registry.governingType ?: return false
    val id = scope.text.substringAfterLast('/')
    return replica.entries().any { it.state in setOf("held", "ready", "sent") && it.deltas.any { delta -> delta.key.type == type.name && delta.key.id.string == id && delta.creates } }
}
internal fun Engine.ignoresEnd(replica: ReplicaState, scope: ScopeRef, kind: String): Boolean {
    if (scope.kind is ScopeRef.Kind.Product) return true
    if (kind != "not-found") return false
    if (awaitsGoverningCreate(replica, scope)) return true
    val type = registry.governingType ?: return false
    if (scope.kind !is ScopeRef.Kind.Tree && scope.kind !is ScopeRef.Kind.Overlay) return false
    val product = registry.scopeOfType(type.name, scope) ?: return false
    val key = RecordKey(type.name, RecordID(scope.text.substringAfterLast('/')))
    return listOf(ViewMode.drawn, ViewMode.stored).any { view(replica, product, key, it)?.life?.isAlive == true }
}
fun Engine.pullRequest(scopes: Collection<ScopeRef>): Json? = write(EngineOperation.pull) { replica ->
    scopes.filter { !awaitsGoverningCreate(replica, it) }.takeIf { it.isNotEmpty() }?.let { pulled ->
        Json.objectOf("scopes" to Json.Arr(pulled.map { Json.objectOf("scope" to Json.of(it.text), "cursor" to replica.cursorOf(it).member("cursor")) }))
    }
}
internal fun Engine.endScope(replica: ReplicaState, scope: ScopeRef, kind: String) {
    val scopes = if (replica.state == "bound" && scope.kind is ScopeRef.Kind.Tree) listOf(scope, ScopeRef.overlay(scope.tree!!)) else listOf(scope)
    for (endedScope in scopes) {
        forgetScope(replica, endedScope)
        replica.forgetJournalScope(endedScope, ended)
        if (replica.known[endedScope.text] != Json.of("gone")) replica.known[endedScope.text] = Json.of(kind)
    }
}
// §7.5 step 2: what a scope's stored cursor has received whole: its seq, one less while it carries a key, and nothing while booting or without one.
internal fun ReplicaState.cleanSeq(scope: ScopeRef): Long? = cursorOf(scope).cursor()?.takeIf { it.mode == "live" }?.let { it.seq - if (it.key == null) 0 else 1 }
// Whether an acked entry of the current epoch is covered: its scope's cursor holds its seq. An opted command's projections are covered one by
// one, each by its own scope's cursor or its scope's end, and recorded as found, so a later reset never draws one again; the command is
// covered once every projection is. A joined projection the cursor covers first rebases what later entries carry of it (§7.7).
internal fun Engine.covers(replica: ReplicaState, entry: Entry): Boolean {
    if (entry.state != "acked" || entry.json["resultEpoch"] != replica.meta["serverEpoch"]) return false
    val predictions = entry.predictions ?: return entry.json.member("resultSeq").long().let { seq -> replica.cleanSeq(entry.scope)?.let { seq <= it } } == true
    for (projection in predictions) {
        if (projection.covered || replica.known[projection.scope.text] == Json.of("gone")) continue
        val clean = replica.cleanSeq(projection.scope)
        if (projection.resultSeq != null && clean != null && projection.resultSeq <= clean) rebaseJoined(replica, entry, projection.scope)
    }
    val settled = predictions.map { projection ->
        val clean = replica.cleanSeq(projection.scope)
        if (replica.known[projection.scope.text] == Json.of("gone") || projection.resultSeq != null && clean != null && projection.resultSeq <= clean) projection.copy(covered = true) else projection
    }
    if (settled != predictions) entry.predictions = settled
    return settled.all { it.covered }
}
internal fun Engine.resolveIfCovered(replica: ReplicaState, entry: Entry) { if (covers(replica, entry)) replica.move(entry, "resolve", ended) }
// One settling transaction of `scope`: the first `count` acked entries it now covers resolve, in commit order. Answers whether covered entries are left.
internal fun Engine.settle(replica: ReplicaState, scope: ScopeRef, count: Int): Boolean {
    val covered = replica.entries().filter { entry -> (entry.scope == scope || entry.predictions?.any { it.scope == scope } == true) && covers(replica, entry) }
    covered.take(count).forEach { replica.move(it, "resolve", ended) }
    return covered.size > count
}
// §7.7 the puller's bound on a joined scope whose pulls keep failing: each projection into `scope` that holds joined predictions is covered unchanged, as an unobserved scope's is, and its command resolves once every projection is covered. Answers whether one was released.
internal fun Engine.releaseJoined(replica: ReplicaState, scope: ScopeRef): Boolean {
    val holding = replica.entries().filter { entry -> joinedPredictions(entry).any { it.first == scope } }
    for (entry in holding) {
        entry.predictions = entry.predictions!!.map { if (it.scope == scope) it.copy(covered = true) else it }
        resolveIfCovered(replica, entry)
    }
    return holding.isNotEmpty()
}
// The release above in its own transaction on the active replica, as the corpus's `releaseJoined` step drives it.
fun Engine.releaseJoined(scope: ScopeRef): Boolean = write(EngineOperation.pull) { releaseJoined(it, scope) }
// §7.7 the scopes that hold the joined predictions of an acknowledged command, which the puller pulls each alone.
internal fun Engine.waitingJoins(replica: ReplicaState): Set<ScopeRef> = replica.entries().flatMap { joinedPredictions(it) }.map { it.first }.toSet()
// §7.7: a failed pull of one scope extends its run of failures; a run due releases what waited on the scope's joined projections in replica
// `replicaID`, while it is active, in one transaction, reported once as `joined`. A release that did not commit keeps the run, so the next
// failure tries again. Answers whether one was released.
internal fun Engine.releaseFaultedJoins(scopes: List<ScopeRef>, status: Int, now: Long, replicaID: String): Boolean {
    val due = lock.withLock { pullFaults.failed(scopes, status, now) } ?: return false
    val released = write(EngineOperation.pull) { replica -> replica.id == replicaID && releaseJoined(replica, due) }
    lock.withLock { pullFaults.ended(due) }
    if (released) report(EngineOperation.joined, EngineOutcome.failure, "pull-fault")
    return released
}
// §7.7 the runs of failed pulls that bound a joined scope's wait, on the monotonic clock; a process starts with none. Only a pull of the scope
// alone that the server answers 5xx extends its run: a batch's failure may be another scope's, and a 4xx (a 429 among them) is no fault of the
// scope. A run ends at a page of the scope, at a release that committed, and when no such failure came for JOINED_PULL_GAP_MS. A failure that
// finds the run JOINED_PULL_FAULT_MS old while some request was answered 200 since the run began, so the server is up, makes the scope due.
class PullFaults {
    private class Run(val first: Long, var last: Long)
    private val runs = mutableMapOf<ScopeRef, Run>()
    private var servedAt: Long? = null
    // A hello, push or pull the server answered 200 at `now`.
    fun served(now: Long) { servedAt = now }
    // A pull of `scopes` the server answered with `status` at `now`: the scope due for release, or null.
    fun failed(scopes: List<ScopeRef>, status: Int, now: Long): ScopeRef? {
        val scope = scopes.singleOrNull()?.takeIf { status in 500..599 } ?: return null
        val run = runs[scope]?.takeIf { now - it.last <= Constants.JOINED_PULL_GAP_MS } ?: return null.also { runs[scope] = Run(now, now) }
        run.last = now
        val served = servedAt
        return scope.takeIf { now - run.first >= Constants.JOINED_PULL_FAULT_MS && served != null && served >= run.first }
    }
    fun ended(scope: ScopeRef) { runs.remove(scope) }
    // A sign-in, a sign-out or a re-identify of the active replica starts every run afresh.
    fun clear() { runs.clear(); servedAt = null }
}
// A scope the replica no longer holds ends what waits on it: an acked entry of that scope resolves, and an opted command's projection there is covered.
internal fun Engine.endScopeProjections(replica: ReplicaState, scope: ScopeRef) {
    for (entry in replica.entries()) {
        if (entry.state != "acked" || entry !in replica.outbox) continue
        val predictions = entry.predictions
        if (predictions == null) { if (entry.scope == scope) replica.move(entry, "resolve", ended); continue }
        if (predictions.any { it.scope == scope && !it.covered }) entry.predictions = predictions.map { if (it.scope == scope) it.copy(covered = true) else it }
        resolveIfCovered(replica, entry)
    }
}
internal fun Engine.checkDigest(replica: ReplicaState, scope: ScopeRef, received: Json, seq: Json, appVersion: String) {
    var record = replica.cursorOf(scope)
    if (record["digestStop"] != null) {
        if (record["digestStop"] == Json.of(appVersion)) return
        record = record.with("digestStop" to null)
    }
    if (record["digest"] == received) replica.cursors[scope.text] = record.with("mismatchReset" to null)
    else {
        diagnostic(Json.objectOf("event" to Json.of("sync-digest-mismatch"), "kind" to Json.of(if (scope.kind is ScopeRef.Kind.Product) "product" else if (scope.kind is ScopeRef.Kind.Tree) "tree" else "overlay"), "seq" to seq))
        replica.cursors[scope.text] = if (record.flag("mismatchReset")) record.with("digestStop" to Json.of(appVersion), "mismatchReset" to null)
        else record.with("cursor" to Json.Null, "mismatchReset" to Json.of(true))
    }
}
// Each row with its hash, which its caller takes before the chunk's transaction (§2.5); the stored row a row replaces is hashed here.
internal fun Engine.receiveRows(replica: ReplicaState, scope: ScopeRef, rows: List<Row>, hashes: List<ScopeDigest>, staging: Boolean) {
    require(rows.size == hashes.size)
    var digest = ScopeDigest(if (staging) replica.staging.getValue(scope.text).member("digest").str() else replica.cursorOf(scope).member("digest").str())
    for ((row, hash) in rows.zip(hashes)) {
        val previous = if (staging) store.stagingRow(replica.id, scope, row.key) else store.row(replica.id, scope, row.key)
        if (previous != null && row.seq < previous.seq) continue
        val type = registry.type(row.key.type)
        val governed = registry.governedScopes(row.key)
        if (row.lattice.life?.isAlive == false) {
            if (type?.identity == "derived") {
                val spent = replica.spent[scope.text]?.arr().orEmpty().filter { it.recordKey != row.key }
                val spentId = Json.objectOf("t" to Json.of(row.key.type), "id" to row.key.id.json, "born" to row.lattice.born!!.json, "seq" to Json.of(row.seq))
                replica.spent[scope.text] = Json.Arr((spent + spentId).sortedWith { a, b -> a.recordKey.compareTo(b.recordKey) })
            }
            governed.forEach { replica.known[it.text] = Json.of("gone"); replica.forgetJournalScope(it, ended); endScopeProjections(replica, it) }
            if (staging) { store.removeStaging(replica.id, scope, row.key) } else store.remove(replica.id, scope, row.key)
            digest -= ScopeDigest.row(previous?.json)
        } else {
            governed.filter { replica.known[it.text] == Json.of("not-found") }.forEach { replica.known.remove(it.text) }
            if (staging) { store.putStaging(replica.id, scope, row) } else store.put(replica.id, scope, row)
            digest = digest - ScopeDigest.row(previous?.json) + hash
        }
        changedRows.add(scope to row.key)
    }
    if (staging) replica.staging[scope.text] = Json.objectOf("digest" to Json.of(digest.hex))
    else replica.cursors[scope.text] = replica.cursorOf(scope).with("digest" to Json.of(digest.hex))
    observe(replica, rows.flatMap { it.stamps }); raiseAdmittedHigh(replica, rows.flatMap { it.stamps })
}
internal fun Engine.applyChunk(replica: ReplicaState, requested: Json, page: Json, rows: List<Row>, hashes: List<ScopeDigest>, first: Boolean) {
    val scope = ScopeRef(page.member("scope"))
    val booting = requested === Json.Null || WireCursor.decode(requested.str()).mode == "boot"
    if (first && requested === Json.Null && store.hasRows(replica.id, scope)) {
        store.beginStaging(replica.id, scope)
        replica.staging[scope.text] = Json.objectOf("digest" to Json.of(ScopeDigest.ZERO.hex))
    }
    replica.cursors[scope.text] = replica.cursorOf(scope)
    receiveRows(replica, scope, rows, hashes, booting && scope.text in replica.staging)
    replica.cursors[scope.text] = replica.cursorOf(scope).with("behind" to Json.of(true))
}
internal fun Engine.finishPage(replica: ReplicaState, requested: Json, page: Json, count: Int, appVersion: String): Boolean {
    val scope = ScopeRef(page.member("scope")); val cursor = WireCursor.decode(page.member("cursor").str())
    var record = replica.cursorOf(scope).with("cursor" to page.member("cursor"), "behind" to page["more"]?.takeIf { it.bool() })
    val booting = requested === Json.Null || WireCursor.decode(requested.str()).mode == "boot"
    if (booting && cursor.mode == "live") {
        replica.staging.remove(scope.text)?.let { staged ->
            store.swapStaging(replica.id, scope)
            changedScopes.add(scope)
            record = record.with("digest" to staged.member("digest"))
        }
        record = record.with("booted" to Json.of(true))
    }
    replica.cursors[scope.text] = record
    val unsettled = settle(replica, scope, count)
    if (cursor.mode == "live" && cursor.key == null && cursor.seq == page.member("seq").long() && scope.text !in replica.staging) checkDigest(replica, scope, page.member("digest"), page.member("seq"), appVersion)
    return unsettled
}
data class PullSlicing(val chunkRows: Int = 128, val settle: Int = 64, val dieAfter: Int = Int.MAX_VALUE) {
    init { require(chunkRows > 0 && settle > 0 && dieAfter >= 0) }
}
fun Engine.onPullResponse(request: Json, response: SyncResponse, timing: RequestTiming, slicing: PullSlicing? = null, appVersion: String = "1", replicaID: String = activeReplica()): List<Json> {
    var pulledFor = replicaID
    val body = response.body
    val accepted = write(EngineOperation.pull) { replica ->
        if (device.active != pulledFor) return@write false
        body?.get("serverTime")?.let { offset(replica, it.long(), timing) }
        if (response.unauthenticated(replica.account)) { replica.meta = replica.meta.with("authPaused" to Json.of(true)); false }
        else if (response.status != 200 || body == null) false
        else {
            if (replica.meta["serverEpoch"] === Json.Null) replica.meta = replica.meta.with("serverEpoch" to body.member("epoch"))
            else if (replica.meta.member("serverEpoch") != body.member("epoch")) epochChange(replica, body.member("epoch").str())
            pulledFor = replica.id
            true
        }
    }
    if (!accepted || body == null) return emptyList()
    var left = slicing?.dieAfter ?: Int.MAX_VALUE
    val outcomes = mutableListOf<Json>()
    for (page in body.member("pages").arr()) {
        if (left <= 0) break
        val scope = ScopeRef(page.member("scope"))
        val requested = request.member("scopes").arr().single { it.member("scope") == page.member("scope") }.member("cursor")
        val early = write(EngineOperation.pull) { replica ->
            if (device.active != pulledFor || scope.text in replica.known || selectedScopes?.let { scope !in it } == true) "outside"
            else if (replica.cursorOf(scope).member("cursor") != requested) "stale"
            else when (val kind = page.member("kind").str()) {
                "reset" -> { replica.cursors[scope.text] = replica.cursorOf(scope).with("cursor" to Json.Null); replica.staging.remove(scope.text); store.dropStaging(replica.id, scope); left--; "reset" }
                "gone", "not-found" -> if (ignoresEnd(replica, scope, kind)) "ignored" else { endScope(replica, scope, kind); left--; kind }
                else -> null
            }
        }
        var outcome = early ?: "applied"
        if (early == null) {
            val rows = page.member("rows").arr().map(::Row)
            var from = 0
            var unsettled = false
            do {
                if (left <= 0) { outcome = "partial"; break }
                val size = slicing?.chunkRows ?: writerSlices.chunkRows(scope)
                val to = minOf(rows.size, from + size)
                val chunk = rows.subList(from, to)
                val hashes = chunk.map { ScopeDigest.row(it.json) }
                var started = 0L
                val applied = write(EngineOperation.pull) { replica ->
                    if (device.active != pulledFor || scope.text in replica.known || selectedScopes?.let { scope !in it } == true) {
                        outcome = "outside"; return@write null
                    }
                    if (replica.cursorOf(scope).member("cursor") != requested) {
                        outcome = "stale"; return@write null
                    }
                    started = System.nanoTime()
                    applyChunk(replica, requested, page, chunk, hashes, from == 0)
                    val finish = to == rows.size && finishPage(replica, requested, page, slicing?.settle ?: writerSlices.settleEntries, appVersion)
                    finish
                }
                val held = System.nanoTime() - started
                if (slicing == null && applied != null) lock.withLock { writerSlices.recordChunk(scope, chunk.size, held) }
                if (applied == null) break
                unsettled = applied; left--; from = to
            } while (from < rows.size)
            while (outcome == "applied" && unsettled) {
                if (left <= 0) { outcome = "unsettled"; break }
                var started = 0L
                var took = 0
                val settled = write(EngineOperation.pull) {
                    if (device.active != pulledFor) return@write null
                    val count = slicing?.settle ?: writerSlices.settleEntries
                    started = System.nanoTime()
                    val before = it.outbox.size
                    val more = settle(it, scope, count)
                    took = before - it.outbox.size
                    more
                }
                val held = System.nanoTime() - started
                if (slicing == null && settled != null) lock.withLock { writerSlices.recordSettle(took, held) }
                if (settled == null) { outcome = "outside"; break }
                unsettled = settled; left--
            }
        }
        outcomes.add(Json.objectOf("scope" to Json.of(scope.text), "outcome" to Json.of(outcome)))
    }
    return outcomes
}
fun Engine.onFrame(frame: Json, appVersion: String = "1", replicaID: String = activeReplica()): String = write(EngineOperation.live) { replica ->
    if (device.active != replicaID) return@write "outside"
    val op = frame.member("op").str()
    if (op !in setOf("change", "gone", "not-found")) return@write "ignored"
    if (replica.account?.let { frame["as"] != Json.of(it) } == true) { replica.meta = replica.meta.with("authPaused" to Json.of(true)); return@write "paused" }
    val scope = ScopeRef(frame.member("scope"))
    if (scope.text in replica.known || selectedScopes?.let { scope !in it } == true) return@write "outside"
    if (op in setOf("gone", "not-found")) {
        if (ignoresEnd(replica, scope, op)) return@write "ignored"
        endScope(replica, scope, op); return@write op
    }
    val record = replica.cursorOf(scope); val cursor = record.cursor()
    val inline = cursor != null && cursor.mode == "live" && cursor.key == null && !record.flag("behind") && frame["epoch"] == replica.meta["serverEpoch"] && frame.member("seq").long() == cursor.seq + 1 && frame["rows"] != null
    if (!inline) return@write "pull"
    val page = Json.objectOf("scope" to Json.of(scope.text), "kind" to Json.of("rows"), "rows" to frame.member("rows"),
        "cursor" to Json.of(WireCursor(frame.member("epoch").str(), "live", frame.member("seq").long()).text), "more" to Json.of(false), "seq" to frame.member("seq"), "digest" to frame.member("digest"))
    val rows = page.member("rows").arr().map(::Row)
    applyChunk(replica, record.member("cursor"), page, rows, rows.map { ScopeDigest.row(it.json) }, true)
    finishPage(replica, record.member("cursor"), page, Int.MAX_VALUE, appVersion)
    "applied"
}
