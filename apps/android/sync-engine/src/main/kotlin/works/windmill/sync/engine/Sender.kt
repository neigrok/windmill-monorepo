package works.windmill.sync.engine

import kotlin.concurrent.withLock
import works.windmill.sync.core.*

data class RequestTiming(val send: ClockReading, val recv: ClockReading)
internal fun Engine.offset(replica: ReplicaState, serverTime: Long, timing: RequestTiming) {
    val (send, recv) = timing
    if (recv.jumped(send)) return
    val previous = replica.meta["clockReading"]?.let(::ClockReading)
    val retained = if (previous != null && recv.jumped(previous)) emptyList() else replica.meta.items("offsetSamples")
    val sample = Json.objectOf("offset" to Json.of(serverTime - Math.floorDiv(send.wall + recv.wall, 2)), "rtt" to Json.of(recv.mono - send.mono))
    val samples = (retained + sample).takeLast(Constants.OFFSET_SAMPLES)
    val best = samples.asReversed().minBy { it.member("rtt").long() }
    replica.meta = replica.meta.with("offsetSamples" to Json.Arr(samples), "clockReading" to recv.json, "serverOffsetMs" to best.member("offset"))
}
// §7.4 held back: the ready entries that depend (§7.7 step 3) on a held or held-back entry or on an orphan awaiting its result, that carry
// the born of a joined prediction (§7.7) until a pull covers its scope, or touch a record an earlier held-back entry touches.
internal fun Engine.heldBack(replica: ReplicaState): Set<Entry> {
    val sources = Dependents(registry)
    val touched = mutableSetOf<Pair<ScopeRef, RecordKey>>()
    val back = mutableSetOf<Entry>()
    val unknown = replica.entries().flatMap { joinedPredictions(it) }.map { (scope, delta) -> Triple(scope, delta.key, delta.lattice.born) }.toSet()
    fun carriesUnknown(entry: Entry) = entry.effects.any { group -> group.deltas.any { delta ->
        listOfNotNull(delta.lattice.born, delta.lattice.life?.stamp).any { Triple(group.scope, delta.key, it) in unknown } } }
    for (entry in replica.entries()) {
        if (entry.state == "ready") {
            val keys = entry.effects.flatMap { group -> group.deltas.map { group.scope to it.key } } + entry.intent.guards.map { entry.scope to it.key }
            if (sources.of(entry).any || carriesUnknown(entry) || keys.any { it in touched }) { back.add(entry); touched.addAll(keys) }
        }
        if (entry.state == "held" || entry in back || entry.json["orphanOf"] != null && entry.state in setOf("sent", "ready")) sources.absorb(entry)
    }
    return back
}
internal fun ReplicaState.pushRequest(intents: List<Intent>) = Json.objectOf("replica" to Json.of(id), "account" to Json.of(account!!),
    "ackThrough" to meta.member("ackThrough"), "intents" to Json.Arr(intents.map { it.json }))
// §7.4: every sent entry, and every entry it numbers, is first conformed (what the registry retires goes) and stored so; a sent one
// changed takes a new digest, and one left with no delta and no command of its own ends as a silent fold ends it, a sent one first
// giving its n back with every later sent entry, as a one-intent 400 does. An emptied one held only what the server no longer keeps, so
// what waits on its gesture hears it landed: an `ok` at no n and no seq.
fun Engine.nextPush(limit: Int = Constants.PUSH_MAX_INTENTS): Json? = write(EngineOperation.push) { replica ->
    require(limit > 0)
    if (replica.state != "bound" || replica.meta.flag("authPaused")) return@write null
    val max = minOf(Constants.PUSH_MAX_INTENTS, limit)
    fun sent() = replica.entries().filter { it.state == "sent" }.sortedBy { it.json.member("n").long() }
    fun endEmptied(entry: Entry) {
        applyIntentResultDeviceWrites(replica, entry.intent, entry.gestureId, PushResult(0, PushResult.Verdict.Ok(0)),
            replica.meta["serverEpoch"]?.orNull()?.str() ?: "")
        replica.move(entry, "silent-fold", ended)
    }
    for (entry in sent()) {
        if (entry.state != "sent") continue
        val conformed = entry.intent.conformed(registry)
        if (conformed.json == entry.intent.json) continue
        if (registry.isEmpty(conformed)) {
            val n = entry.json.member("n").long()
            replica.meta = replica.meta.with("nextN" to Json.of(n))
            sent().filter { it.json.member("n").long() >= n }.forEach { replica.move(it, "rewind", ended) }
            endEmptied(entry)
            continue
        }
        entry.intent = conformed
        entry.json = entry.json.with("digest" to Json.of(conformed.digest))
    }
    if (sent().none { it.intent.command != null }) {
        val intents = sent().map { it.intent }.toMutableList()
        var back = heldBack(replica)
        for (entry in replica.entries().filter { it.state == "ready" }) {
            if (entry !in replica.outbox || entry.state != "ready") continue
            if (entry.inverseOf != null) {
                if (!passesBarrier(replica, entry)) break
                back = heldBack(replica)
                if (entry !in replica.outbox) continue
            }
            if (entry in back) { if (entry.intent.command != null) break; continue }
            val conformed = entry.intent.conformed(registry)
            if (conformed.json != entry.intent.json) {
                if (registry.isEmpty(conformed)) { endEmptied(entry); continue }
                entry.intent = conformed
            }
            val n = replica.meta.member("nextN").long()
            val intent = entry.intent.copy(n = n)
            if (replica.pushRequest(listOf(intent)).jcs.encodeToByteArray().size > pushMaxBytes) {
                refuse(replica, entry, "outgrown", "too-large"); back = heldBack(replica); continue
            }
            if (intents.size >= max || intents.isNotEmpty() && replica.pushRequest(intents + intent).jcs.encodeToByteArray().size > pushMaxBytes) break
            entry.intent = intent
            entry.json = entry.json.with("n" to Json.of(n), "digest" to Json.of(intent.digest))
            replica.move(entry, "number", ended); replica.meta = replica.meta.with("nextN" to Json.of(n + 1)); intents.add(intent)
            if (intent.command != null) break
        }
    }
    sent().take(max).takeIf { it.isNotEmpty() }?.let { replica.pushRequest(it.map { it.intent }) }
}
// §2.4 Product rails: why a replica at HELLO_COMPOSITION_SCHEMA or above stops on a 200 hello. It takes one only from a server that names its own composition.
sealed interface HelloStop {
    val json: Json
    data class CompositionMissing(val expected: String) : HelloStop {
        override val json: Json get() = Json.objectOf("stopped" to Json.of("composition-missing"), "expected" to Json.of(expected))
    }
    data class CompositionMismatch(val expected: String, val served: String) : HelloStop {
        override val json: Json get() = Json.objectOf("stopped" to Json.of("composition-mismatch"), "expected" to Json.of(expected), "served" to Json.of(served))
    }
}
internal fun SyncResponse.helloStop(registry: Registry): HelloStop? {
    if (status != 200 || !registry.helloNamesComposition) return null
    val served = body?.get("composition") as? Json.Str ?: return HelloStop.CompositionMissing(registry.name)
    if (served.value != registry.name) return HelloStop.CompositionMismatch(registry.name, served.value)
    return null
}
// §9.2: a hello's offset sample, the pause of an answer handled as a 401, which forgets the server's schema, and the schema a 200
// served as the account advertises, which gates what a version declares (§2.4). A hello that stops the replica applies nothing, stops the
// whole store, and answers why; any other answers null, and a 200 among them clears the store's stop.
fun Engine.onHello(response: SyncResponse, timing: RequestTiming): HelloStop? {
    val stop = response.helloStop(registry)
    if (stop != null) {
        compositionStop = stop
        return stop
    }

    write(EngineOperation.hello) { replica ->
        response.body?.get("serverTime")?.let { offset(replica, it.long(), timing) }
        if (response.unauthenticated(replica.account)) replica.meta = replica.meta.with("authPaused" to Json.of(true), "serverSchema" to null)
        else if (response.status == 200 && replica.account != null) response.body?.get("schema")?.let { replica.meta = replica.meta.with("serverSchema" to it) }
    }
    if (response.status == 200) compositionStop = null
    return null
}
fun Engine.onPushResponse(request: Json, response: SyncResponse, timing: RequestTiming, dieAfter: Int = Int.MAX_VALUE): Json? {
    val body = response.body
    val requestedReplica = request.member("replica").str()
    var unreadable = emptySet<Long>()
    val proceed = write(EngineOperation.push) { _ ->
        val replica = device.replicas.firstOrNull { it.id == requestedReplica } ?: return@write false
        if (response.status == 200 && body != null && !response.unauthenticated(replica.account)) unreadable = unreadableResults(replica, body)
        if (response.unauthenticated(replica.account)) {
            body?.get("serverTime")?.let { offset(replica, it.long(), timing) }
            replica.meta = replica.meta.with("authPaused" to Json.of(true)); return@write false
        }
        if (unreadable.isNotEmpty()) diagnostic(Json.objectOf("event" to Json.of("sync-push-malformed")))
        if (response.status == 409) {
            validateResponse("push-conflict", body ?: throw JsonError("response"))
            offset(replica, body.member("serverTime").long(), timing)
            val epoch = body.member("epoch")
            if (replica.meta["serverEpoch"] !== Json.Null && replica.meta["serverEpoch"] != epoch) epochChange(replica, epoch.str())
            else {
                replica.meta = replica.meta.with("serverEpoch" to epoch)
                reidentify(replica); actor = identities.actorID()
            }
            return@write false
        }
        if (response.status == 200 && body != null && replica.meta["serverEpoch"] !== Json.Null && replica.meta["serverEpoch"] != body["epoch"]) {
            validateResponse("push", body)
            offset(replica, body.member("serverTime").long(), timing)
            recoverPushEpoch(replica, body, unreadable)
            return@write false
        }
        body?.get("serverTime")?.let { offset(replica, it.long(), timing) }
        true
    }
    if (!proceed) return null
    if (response.status in setOf(400, 413)) return write(EngineOperation.push) { _ ->
        val replica = device.replicas.firstOrNull { it.id == requestedReplica } ?: return@write null
        if (response.status == 400) diagnostic(Json.objectOf("event" to Json.of("sync-push-malformed")))
        val intents = request.member("intents").arr()
        if (intents.size > 1) return@write Json.objectOf("limit" to Json.of((intents.size + 1) / 2))
        val n = intents.single().member("n").long()
        replica.entries().firstOrNull { it.state == "sent" && it.json.member("n").long() == n }?.let { entry ->
            replica.meta = replica.meta.with("nextN" to Json.of(n))
            replica.entries().filter { it.state == "sent" && it.json.member("n").long() > n }.forEach { replica.move(it, "rewind", ended) }
            onRefused(replica, entry, Json.objectOf("s" to Json.of("refused"), "code" to Json.of(if (response.status == 400) "invalid" else "too-large")), body ?: Json.objectOf())
        }; null
    }
    if (response.status != 200 || body == null) return null
    var left = dieAfter
    val results = body.member("results").arr().sortedBy { it.member("n").long() }
    var from = 0
    do {
        if (left <= 0) return null
        val size = if (dieAfter == Int.MAX_VALUE) writerSlices.resultsPerBatch else 1
        val to = minOf(results.size, from + size)
        var started = 0L
        val handled = write(EngineOperation.push) { _ ->
            val replica = device.replicas.firstOrNull { it.id == requestedReplica } ?: return@write null
            if (replica.meta["serverEpoch"] !== Json.Null && replica.meta["serverEpoch"] != body["epoch"]) {
                validateResponse("push", body)
                recoverPushEpoch(replica, body, unreadable)
                return@write null
            }
            started = System.nanoTime()
            var recorded = 0
            for (result in results.subList(from, to)) {
                val entry = replica.entries().firstOrNull { it.state == "sent" && it.json.member("n") == result.member("n") } ?: continue
                if (replica.meta["serverEpoch"] === Json.Null) replica.meta = replica.meta.with("serverEpoch" to body.member("epoch"))
                if (result.member("s").str() == "refused") {
                    onRefused(replica, entry, result, body)
                    if (entry !in replica.outbox) replica.retainOutcome(entry.id, Attempt(body.member("epoch").str(), result.member("n").long(), ok = false))
                    replica.applyInverseResult(entry, result, body.member("epoch").str())
                } else acceptPushResult(replica, entry, result, body.member("epoch").str(), unreadable)
                recorded++
            }
            if (to == results.size) {
                if (replica.meta["serverEpoch"] === Json.Null) replica.meta = replica.meta.with("serverEpoch" to body.member("epoch"))
                replica.meta = replica.meta.with("ackThrough" to Json.of(minOf(body.member("lastN").long(), body["retry"]?.member("n")?.long()?.minus(1) ?: Long.MAX_VALUE)))
            }
            recorded
        } ?: return null
        val held = System.nanoTime() - started
        if (dieAfter == Int.MAX_VALUE) lock.withLock { writerSlices.recordResults(handled, held) }
        left -= handled; from = to
    } while (from < results.size)
    return null
}

// An opted command's ok result carries its receipts, which must name every scope it predicted, under the identities its write map gives.
private fun Engine.receipts(entry: Entry, result: Json): List<EffectReceipt> {
    val write = result.items("write").map(::WriteMapEntry)
    val required = entry.predictions!!.map { registry.remappedScope(it.scope, write, entry.json.items("writeTargets")) }
    return EffectReceipt.read(registry, entry.scope, required, result.member("seq").long(), result["detail"])
}

// What a 200 acknowledges is checked before anything of it applies, its offset sample included, each result against the entry it applies
// to, the sent entry at its n: an entry acknowledged under an earlier replica id keeps its old n until it settles, and no result answers it.
// A continuation naming an n before a result or past `lastN + 1`, or a response over SCOPED_RESPONSE_MAX_BYTES that answers an opted
// entry, throws, and the response changes nothing. An `ok` whose receipt or inverse outcomes fail their check is unreadable: its n is in
// the set answered, and it still acknowledges its entry.
private fun Engine.unreadableResults(replica: ReplicaState, body: Json): Set<Long> {
    body["retry"]?.let { retry ->
        val n = retry.member("n").long(1); retry.member("retryAfterMs").long(0)
        if (n > body.member("lastN").long(0) + 1 || body.items("results").any { it.member("n").long() >= n }) throw JsonError("push-continuation")
    }
    return body.items("results").mapNotNull { result ->
        val entry = replica.entries().firstOrNull { it.state == "sent" && it.json["n"] == result["n"] } ?: return@mapNotNull null
        if (result.member("s").str() != "ok") return@mapNotNull null
        if (entry.predictions != null && body.jcs.encodeToByteArray().size > Constants.SCOPED_RESPONSE_MAX_BYTES) throw JsonError("scoped-response")
        try {
            replica.checkInverseResult(entry, result)
            if (entry.predictions != null) receipts(entry, result) else if (result["detail"]?.get("windmillKit") != null) throw JsonError("scoped-receipt")
            null
        } catch (_: JsonError) { result.member("n").long() }
    }.toSet()
}

// One `ok`'s transaction. An unreadable one still acknowledges its entry, since the server holds the write: it records no receipt, every
// projection ends at once and the pull brings the rows, but a joined one, which the next pull of its scope covers and rebases (§7.7), its
// source's history proves nothing, and an inverse slot settles skipped `invalid`.
private fun Engine.acceptPushResult(replica: ReplicaState, entry: Entry, result: Json, epoch: String, unreadable: Set<Long>) {
    val n = result.member("n").long()
    val effects = if (entry.predictions != null && n !in unreadable) receipts(entry, result) else null
    applyIntentResultDeviceWrites(replica, entry.intent, entry.gestureId, PushResult(result), epoch)
    replica.move(entry, "ok", ended)
    entry.json = entry.json.with("resultSeq" to result.member("seq"), "resultEpoch" to Json.of(epoch))
    raiseAdmittedHigh(replica, entry.intent.deltas.flatMap { it.lattice.stamps })
    result["write"]?.let { applyWriteMap(replica, entry, it.arr()) }
    if (n in unreadable) {
        val joined = joinedScopes(entry)
        entry.predictions = entry.predictions?.map { if (it.scope in joined) it.copy(resultSeq = 0) else it.copy(covered = true) }
        replica.retainOutcome(entry.id, Attempt(epoch, n, ok = true))
        resolveIfCovered(replica, entry)
        replica.applyInverseResult(entry, Json.objectOf("s" to Json.of("refused"), "code" to Json.of("invalid")), epoch)
        return
    }
    if (effects != null) applyReceipt(replica, entry, effects, result.items("write"))
    replica.retainOutcome(entry.id, Attempt(epoch, n, ok = true, entry.acceptedEffects))
    replica.stepPreimagesOver(entry)
    replica.resolveReferences(entry, epoch)
    replica.applyInverseResult(entry, result, epoch)
    resolveIfCovered(replica, entry)
}

private fun Engine.recoverPushEpoch(replica: ReplicaState, body: Json, unreadable: Set<Long>) {
    val epoch = body.member("epoch").str()
    if (replica.entries().none { it.state == "acked" && it.json["resultEpoch"] != Json.of(epoch) }) {
        for (result in body.items("results").sortedBy { it.member("n").long() }) {
            if (result.member("s").str() != "ok") continue
            val entry = replica.entries().firstOrNull { it.state == "sent" && it.json.member("n") == result.member("n") } ?: continue
            acceptPushResult(replica, entry, result, epoch, unreadable)
        }
    }
    epochChange(replica, epoch)
}

class SenderWait {
    var k = 0; private set
    var until = 0L; private set
    var floor = 0L; private set
    var afterSkew = false; private set
    // The wait as the last kick left it, and how many kicks have landed: a restore puts back the wait it found, or, when a kick has
    // landed since, the wait that kick left, so a push that must not count never undoes a kick.
    private var kicks = 0L
    private var kicked: Snapshot? = null
    internal class Snapshot(val k: Int, val until: Long, val afterSkew: Boolean, val kicks: Long)
    internal fun snapshot() = Snapshot(k, until, afterSkew, kicks)
    internal fun restoreBackoff(earlier: Snapshot) {
        val back = if (earlier.kicks == kicks) earlier else kicked ?: return
        k = back.k; until = maxOf(floor, back.until); afterSkew = back.afterSkew
    }
    fun backoff(now: Long, draw: (Int) -> Int, liveHint: Boolean = false, afterSkew: Boolean = false) {
        until = maxOf(floor, now + draw(minOf(if (liveHint) 30_000L else 300_000L, 1_000L shl minOf(k, 9)).toInt()))
        k++; this.afterSkew = afterSkew
    }
    // A step that failed in a way it did not expect: the backoff steps on, but a clock-skew hold keeps its end.
    fun failed(now: Long, draw: (Int) -> Int, liveHint: Boolean = false) { if (afterSkew && now < until) return; backoff(now, draw, liveHint) }
    fun unavailable(now: Long, retryAfterMs: Long, draw: (Int) -> Int, liveHint: Boolean = false) { floor = now + retryAfterMs; backoff(now, draw, liveHint) }
    fun retry(now: Long, retryAfterMs: Long) { floor = now + retryAfterMs; until = maxOf(until, floor) }
    fun results(codes: List<String>, now: Long, draw: (Int) -> Int, liveHint: Boolean = false) {
        if ("clock-skew" in codes) backoff(now, draw, liveHint, true) else if (codes.isNotEmpty()) k = 0
    }
    fun kick(now: Long) {
        if (afterSkew && now < until) return
        k = 0; until = maxOf(now, floor); afterSkew = false; kicks++
        kicked = snapshot()
    }
    // Asked for by a person: due now unless a retry-after holds, and the backoff keeps its step.
    fun ask(now: Long) { if (afterSkew && now < until) return; until = maxOf(now, floor) }
    fun due(now: Long) = now >= until
    fun leaveMayPush(now: Long) = now >= floor
}

// A product's device writes for an intent's result. A key the product declares no row for is the hook's own failure (§7.4 Result batches).
internal fun Engine.applyIntentResultDeviceWrites(replica: ReplicaState, intent: Intent, gestureId: String,
    result: PushResult, epoch: String) {
    val product = registry.product(intent.scope) ?: return
    val declared = registry.products[product]?.get("device")?.obj()?.values.orEmpty().map { Pattern(it.member("keyPattern").str()) }
    val rows = replica.device[product]?.obj().orEmpty().toMutableMap()
    val writes = productHook {
        deviceHooks.intentResultWrites(intent, result, epoch, gestureId, rows.toMap()).onEach { write ->
            if (declared.none { it.matches(write.key) }) throw works.windmill.sync.api.CommitFailure.malformed("device-key")
        }
    }
    for (write in writes) {
        if (write.value == null) rows.remove(write.key) else rows[write.key] = write.value!!
    }
    if (rows.isEmpty()) replica.device.remove(product) else replica.device[product] = Json.Obj(rows.toList())
}
