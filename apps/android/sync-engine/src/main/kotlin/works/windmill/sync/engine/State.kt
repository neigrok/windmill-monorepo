package works.windmill.sync.engine

import works.windmill.sync.api.Notice
import works.windmill.sync.api.NoticeContent
import works.windmill.sync.core.*

internal fun Json.items(key: String): List<Json> = get(key)?.arr() ?: emptyList()
internal fun Json.fields(key: String): Map<String, Json> = get(key)?.obj() ?: emptyMap()
internal fun Json.flag(key: String): Boolean = get(key)?.bool() ?: false
internal val Json.recordKey: RecordKey get() = RecordKey(member("t").str(), RecordID(member("id")))

// One scope's share of an opted command's prediction (§7.1 step 4). It draws over that scope's confirmed rows until
// the scope covers the command's accepted `resultSeq` (§7.5), and stays, covered, while the command's other scopes wait.
internal data class Projection(val scope: ScopeRef, val deltas: List<Delta>, val resultSeq: Long? = null, val covered: Boolean = false) {
    constructor(json: Json) : this(ScopeRef(json.member("scope")), json.member("d").arr().map(::Delta), json["resultSeq"]?.long(), json["covered"]?.bool() ?: false)
    val json: Json get() = Json.Obj(buildList {
        add("scope" to scope.json); add("d" to Json.Arr(deltas.map(Delta::json)))
        resultSeq?.let { add("resultSeq" to Json.of(it)) }
        if (covered) add("covered" to Json.of(true))
    })
}

// Every view reads the deltas of every entry, so an entry decodes its intent and predictions once:
// Json is immutable, and a value is decoded again only when the entry holds a different instance.
internal class Entry(var json: Json) {
    private class Decoded<T>(val source: Json, val value: T)
    private var decodedIntent: Decoded<Intent>? = null
    private var decodedPredict: Decoded<List<Delta>>? = null
    private var decodedPredictions: Decoded<List<Projection>>? = null
    private var decodedEffects: Decoded<List<ScopedDeltas>>? = null
    private var decodedActive: Decoded<List<ScopedDeltas>>? = null
    private var decodedOrder: Decoded<Long>? = null
    private fun <T> Decoded<T>?.of(source: Json, decode: (Json) -> T): Decoded<T> =
        this?.takeIf { it.source === source } ?: Decoded(source, decode(source))
    val id get() = json.member("localId").str()
    val gestureId get() = json.member("gestureId").str()
    val scope get() = ScopeRef(json.member("scope"))
    val stamp get() = Stamp(json.member("stamp").str())
    // Every read of the outbox sorts it by this.
    val order: Long get() = decodedOrder.of(json) { it.member("commitOrder").long() }.also { decodedOrder = it }.value
    // The inverse request whose slot this entry is (§7.3 Undo of an act), or null.
    val inverseOf: String? get() = json["inverseOf"]?.str()
    var state: String
        get() = json.member("state").str()
        set(value) { json = json.with("state" to Json.of(value)) }
    var intent: Intent
        get() = decodedIntent.of(json.member("intent"), ::Intent).also { decodedIntent = it }.value
        set(value) { json = json.with("intent" to value.json) }
    var predict: List<Delta>
        get() = json["predict"]?.let { source -> decodedPredict.of(source) { it.arr().map(::Delta) }.also { decodedPredict = it }.value }.orEmpty()
        set(value) { json = json.with("predict" to value.takeIf { it.isNotEmpty() }?.let { Json.Arr(it.map(Delta::json)) }) }
    // An opted command's projections, its origin's first and always present; null for every other entry, which keeps `predict`.
    var predictions: List<Projection>?
        get() = json["predictions"]?.let { source -> decodedPredictions.of(source) { it.arr().map(::Projection) }.also { decodedPredictions = it }.value }
        set(value) { json = json.with("predictions" to value?.let { Json.Arr(it.map(Projection::json)) }) }
    // The versions an opted command's receipt accepted, kept for a replay to rebase on (§7.4).
    var acceptedEffects: List<EffectReceipt>
        get() = json.items("acceptedEffects").map(::EffectReceipt)
        set(value) { json = json.with("acceptedEffects" to value.takeIf { it.isNotEmpty() }?.let { Json.Arr(it.map(EffectReceipt::json)) }) }
    // What the entry predicts, by scope: an opted command's projections, or a command's legacy `predict` in its origin.
    val predicted: List<ScopedDeltas> get() = predictions?.map { ScopedDeltas(it.scope, it.deltas) } ?: listOf(ScopedDeltas(scope, predict))
    // Every delta the entry holds, by scope: its intent belongs to its origin. Dependency and identity recovery read them all.
    val effects: List<ScopedDeltas> get() = decodedEffects.of(json) { stored(active = false) }.also { decodedEffects = it }.value
    // The deltas views draw: an opted command's covered projections no longer do, its intent leaves with its origin's, and once its
    // receipt applies its intent draws at the versions the server accepted.
    val active: List<ScopedDeltas> get() = decodedActive.of(json) { stored(active = true) }.also { decodedActive = it }.value
    private fun stored(active: Boolean): List<ScopedDeltas> {
        val predictions = predictions ?: return listOf(ScopedDeltas(scope, intent.deltas + predict))
        val ordinary = if (active) acceptedOrdinary() else intent.deltas
        return predictions.filter { !active || !it.covered }.map { ScopedDeltas(it.scope, (if (it.scope == scope) ordinary else emptyList()) + it.deltas) }
    }
    // Copies of the numbered intent's deltas, each register its origin receipt versions at that version; the intent itself never changes.
    private fun acceptedOrdinary(): List<Delta> {
        val rows = acceptedEffects.firstOrNull { it.scope == scope }?.rows.orEmpty()
        return intent.deltas.map { delta ->
            rows.firstOrNull { it.key == delta.key }?.slots.orEmpty().fold(delta) { accepted, slot ->
                val stamp = slot.stamp ?: return@fold accepted
                val lattice = accepted.lattice
                val versioned = when (slot.kind) {
                    Slot.Kind.born -> Lattice(lattice.life, lattice.born?.let { stamp }, lattice.fields)
                    Slot.Kind.life -> Lattice(lattice.life?.copy(stamp = stamp), lattice.born, lattice.fields)
                    else -> Lattice(lattice.life, lattice.born, lattice.fields.mapValues { (name, register) -> if (name == slot.name) register.copy(stamp = stamp) else register })
                }
                accepted.copy(lattice = versioned)
            }
        }
    }
    val deltas: List<Delta> get() = effects.flatMap { it.deltas }
    fun activeDeltas(scope: ScopeRef): List<Delta> = active.filter { it.scope == scope }.flatMap { it.deltas }
    // An entry a transaction changes apart from this one, which keeps what this one decoded: the JSON it decoded is the same.
    fun copy(): Entry = Entry(json).also { copy ->
        copy.decodedIntent = decodedIntent; copy.decodedPredict = decodedPredict; copy.decodedPredictions = decodedPredictions
        copy.decodedEffects = decodedEffects; copy.decodedActive = decodedActive; copy.decodedOrder = decodedOrder
    }
    // One projection a scope after a remap gives two the same scope: their deltas join, and the scope is covered only when both were.
    fun mergePredictions() {
        val groups = predictions?.groupBy { it.scope } ?: return
        predictions = EffectReceipt.ordered(scope, groups.keys).map { target ->
            val values = groups[target].orEmpty()
            Projection(target, values.flatMap { it.deltas }, values.mapNotNull { it.resultSeq }.maxOrNull(), values.isNotEmpty() && values.all { it.covered })
        }
    }
}

internal data class OutboxDelta(val entry: Entry, val delta: Delta)
// What a view of one record joins: its stored row, null where the store holds none, and the outbox deltas that draw on it, in commit order.
internal data class RecordSources(val key: RecordKey, val row: Row?, val outbox: List<OutboxDelta>)

// engine.md §7.6: a stored notice as a reader reads it: each part of its wire type, in a scope of a product the registry declares.
// Stored notices come from older builds and other devices, so one that does not decode hides only itself: every read passes over
// it and counts it, and nothing rewrites or deletes it.
internal class StoredNotice private constructor(val json: Json, registry: Registry) {
    val id = json.member("id").str()
    val scope = ScopeRef(json.member("scope"))
    val product = requireNotNull(registry.product(scope)) { "scope-of-no-product" }
    val code = RefusalCode(json.member("code").str())
    val content = content(json.member("content"))
    val at = json.member("at").long()
    val dismissed = json.flag("dismissed")

    val notice get() = Notice(id, product, scope, code, json["detail"], content, at, dismissed)

    companion object {
        fun decode(json: Json, registry: Registry): StoredNotice? = try { StoredNotice(json, registry) } catch (_: IllegalArgumentException) { null }
        private fun content(json: Json): NoticeContent = NoticeContent(json.items("d").map(::Delta), json["cmd"]?.let(::Command),
            json.items("dependents").map(::content), json["predictions"]?.arr()?.map(::ScopedDeltas), json["scope"]?.let(::ScopeRef))
    }
}

internal class ReplicaState(input: Json) {
    var meta = input.member("meta")
    val id get() = meta.member("replica").str()
    val state get() = meta.member("state").str()
    val account get() = meta["account"]?.str()
    val outbox = input.items("outbox").map(::Entry).toMutableList()
    val notices = input.items("notices").toMutableList()
    // The stored notices that decode, in the order they were written; `unreadNotices` counts the rest.
    fun readableNotices(registry: Registry): List<StoredNotice> = notices.mapNotNull { StoredNotice.decode(it, registry) }
    fun unreadNotices(registry: Registry): Int = notices.size - readableNotices(registry).size
    val cursors = input.fields("cursors").toMutableMap()
    val known = input.fields("known").toMutableMap()
    val spent = input.fields("spentIds").toMutableMap()
    val staging = input.fields("staging").toMutableMap()
    val device = input.fields("device").toMutableMap()
    // K-3: the acts opted into Undo, the inverse requests that read them and the held cancellations' receipts (Journal.kt).
    val journal = input.items("journal").map(::ReversibleAct).toMutableList()
    val inverses = input.items("inverses").map(::InverseRequest).toMutableList()
    val cancellations = input.items("cancellations").map(::CancellationReceipt).toMutableList()
    fun entries() = outbox.sortedBy { it.order }
    // §2.5 the scope's spent id of a record, `{t, id, born, seq?}`, or null where the scope keeps none.
    fun spentId(scope: ScopeRef, key: RecordKey): Json? = spent[scope.text]?.arr()?.firstOrNull { it.recordKey == key }
    fun spentBorn(scope: ScopeRef, key: RecordKey): Stamp? = spentId(scope, key)?.get("born")?.str()?.let(::Stamp)
    fun nextCommitOrder() = (outbox.maxOfOrNull { it.order } ?: 0) + 1
    fun entry(localId: String): Entry? = outbox.firstOrNull { it.id == localId }
    // A gesture id an outbox entry, a notice (`notice:<gestureId>/<k>`), a reversible act, an inverse request or a cancellation carries.
    fun carriesGesture(gestureId: String) = outbox.any { it.gestureId == gestureId } ||
        notices.any { notice -> (notice["id"] as? Json.Str)?.value?.removePrefix("notice:")?.substringBeforeLast('/') == gestureId } ||
        journal.any { it.actId == gestureId } || inverses.any { it.requestId == gestureId || it.inverseActId == gestureId } ||
        cancellations.any { it.inverseActId == gestureId }
    // This replica as `ReplicaState(json())` reads it, for a transaction to change while this one stays as the store holds it: its lists
    // and maps in the order its JSON gives them, each entry with what it decoded, and every JSON value shared, since none ever changes.
    fun copy(): ReplicaState = ReplicaState(Json.objectOf("meta" to meta)).also { copy ->
        copy.outbox += entries().map(Entry::copy)
        copy.notices += notices
        for ((values, copied) in listOf(cursors to copy.cursors, known to copy.known, spent to copy.spent, staging to copy.staging, device to copy.device)) {
            values.entries.sortedBy { it.key }.forEach { (key, value) -> copied[key] = value }
        }
        copy.journal += journal.sortedWith { a, b -> compareBytes(a.actId, b.actId) }.map { ReversibleAct(it.json) }
        copy.inverses += inverses.sortedWith { a, b -> compareBytes(a.requestId, b.requestId) }.map { InverseRequest(it.json) }
        copy.cancellations += cancellations.sortedWith { a, b -> compareBytes(a.inverseActId, b.inverseActId) }.map { CancellationReceipt(it.json) }
    }
    fun json(): Json = Json.Obj(buildList {
        add("meta" to meta)
        if (outbox.isNotEmpty()) add("outbox" to Json.Arr(entries().map { it.json }))
        if (notices.isNotEmpty()) add("notices" to Json.Arr(notices))
        for ((key, values) in listOf("cursors" to cursors, "known" to known, "spentIds" to spent, "staging" to staging, "device" to device)) {
            if (values.isNotEmpty()) add(key to Json.Obj(values.toList()))
        }
        if (journal.isNotEmpty()) add("journal" to Json.Arr(journal.sortedWith { a, b -> compareBytes(a.actId, b.actId) }.map { it.json }))
        if (inverses.isNotEmpty()) add("inverses" to Json.Arr(inverses.sortedWith { a, b -> compareBytes(a.requestId, b.requestId) }.map { it.json }))
        if (cancellations.isNotEmpty()) add("cancellations" to Json.Arr(cancellations.sortedWith { a, b -> compareBytes(a.inverseActId, b.inverseActId) }.map { it.json }))
    })
    fun move(entry: Entry, event: String, ended: MutableList<Json>, orphan: String? = null) {
        val next = Machines.intent.transition(entry.state, event)
        if (next in setOf("undone", "resolved", "refused", "discarded")) {
            outbox.remove(entry)
            ended.add(Json.Obj(buildList {
                add("localId" to Json.of(entry.id)); add("outcome" to Json.of(next)); add("event" to Json.of(event))
                (orphan ?: entry.json["orphanOf"]?.str())?.let { add("orphanOf" to Json.of(it)) }
            }))
        } else {
            entry.state = next
            if (next == "ready") {
                entry.json = entry.json.with("n" to null, "digest" to null, "resultSeq" to null, "resultEpoch" to null)
                entry.intent = entry.intent.copy(n = null)
            }
        }
    }
}

internal class DeviceState(input: Json) {
    var meta = input["meta"] ?: Json.objectOf()
    var active = input.member("active").orNull()?.str()
    val replicas = input.items("replicas").map(::ReplicaState).toMutableList()
    fun current(): ReplicaState = replicas.firstOrNull { it.id == active }
        ?: throw IllegalStateException("no-active-replica")
    // This device as `DeviceState(json())` reads it, its replicas copied as `ReplicaState.copy` copies them: a transaction changes the copy, and
    // one that fails leaves this device as the store holds it.
    fun copy(): DeviceState = DeviceState(Json.objectOf("meta" to meta, "active" to (active?.let(Json::of) ?: Json.Null))).also { copy ->
        copy.replicas += replicas.sortedWith { a, b -> compareBytes(a.id, b.id) }.map(ReplicaState::copy)
    }
    fun json(): Json = Json.Obj(buildList {
        if (meta.obj().isNotEmpty()) add("meta" to meta)
        add("active" to (active?.let(Json::of) ?: Json.Null))
        add("replicas" to Json.Arr(replicas.sortedWith { a, b -> compareBytes(a.id, b.id) }.map { it.json() }))
    })
    fun carriesGesture(id: String) = replicas.any { it.carriesGesture(id) }
}

// A member of a replica's part that a transaction changed, keyed in its part: as it was, null where it was absent, and as it is, null where it went.
internal class Changed<T>(val previous: T?, val next: T?)

// What one transaction changed of a replica against `previous`, the replica it started from, part by part as `ReplicaState.json()` gives
// them; one it did not start with changed whole. Its JSON changed exactly where a part did. A value that stayed is the very instance it was,
// so only what the transaction replaced is compared by its JCS.
internal class ReplicaChange(val previous: ReplicaState?, val replica: ReplicaState) {
    val meta = previous?.meta != replica.meta
    // The entries themselves, so what each decoded is read again by the store and by what the write publishes. An outbox holding the very
    // entries it held, in their order, is unchanged: most transactions leave it so, and that is told without keying it.
    val outbox = if (previous != null && previous.outbox.size == replica.outbox.size && previous.outbox.indices.all { previous.outbox[it].json === replica.outbox[it].json })
        emptyMap() else changed(previous?.entries().orEmpty().associateBy { it.id }, replica.entries().associateBy { it.id }) { it.json }
    val notices = previous?.notices != replica.notices
    val cursors = changed(previous?.cursors.orEmpty(), replica.cursors)
    val known = changed(previous?.known.orEmpty(), replica.known)
    val spent = changed(previous?.spent.orEmpty(), replica.spent)
    val staging = changed(previous?.staging.orEmpty(), replica.staging)
    val device = changed(previous?.device.orEmpty(), replica.device)
    val journal = changed(previous?.journal.orEmpty().associate { it.actId to it.json }, replica.journal.associate { it.actId to it.json })
    val inverses = changed(previous?.inverses.orEmpty().associate { it.requestId to it.json }, replica.inverses.associate { it.requestId to it.json })
    val cancellations = changed(previous?.cancellations.orEmpty().associate { it.inverseActId to it.json },
        replica.cancellations.associate { it.inverseActId to it.json })
    val isEmpty: Boolean get() = !meta && !notices &&
        listOf(outbox, cursors, known, spent, staging, device, journal, inverses, cancellations).all { it.isEmpty() }

    companion object {
        // The members of a part whose JSON differs, in the order `next` holds them, then those it no longer holds.
        fun changed(previous: Map<String, Json>, next: Map<String, Json>): Map<String, Changed<Json>> = changed(previous, next) { it }
        fun <T> changed(previous: Map<String, T>, next: Map<String, T>, json: (T) -> Json): Map<String, Changed<T>> = buildMap {
            for ((key, value) in next) previous[key].let { was -> if (was == null || json(was) != json(value)) put(key, Changed(was, value)) }
            for ((key, value) in previous) if (key !in next) put(key, Changed(value, null))
        }
    }
}

// What one transaction changed of the device against `before`, the device it started from: the store writes these parts alone. Its replicas
// are paired by id, in the order `DeviceState.json()` gives them; a replica no longer found by its id, as a re-identified one, left, and its
// new id is one the transaction did not start with.
internal class DeviceChange(val before: DeviceState, val after: DeviceState) {
    val meta = before.meta != after.meta
    val active = before.active != after.active
    val replicas = after.replicas.sortedWith { a, b -> compareBytes(a.id, b.id) }.map { replica ->
        ReplicaChange(before.replicas.firstOrNull { it.id == replica.id }, replica)
    }
    val left = before.replicas.filter { replica -> after.replicas.none { it.id == replica.id } }
    val isEmpty: Boolean get() = !meta && !active && left.isEmpty() && replicas.all { it.isEmpty }
    // Every outbox entry whose JSON changed, as it was and as it is: one a replica holds changed already, and one that left a replica and
    // joined another whole did not.
    fun entries(): List<Entry> {
        val changes = replicas.flatMap { it.outbox.values }
        val gone = (left.flatMap { it.outbox } + changes.filter { it.next == null }.mapNotNull { it.previous }).associateBy { it.id }
        val added = changes.filter { it.previous == null }.mapNotNull { it.next }.associateBy { it.id }
        val moved = (gone.keys + added.keys).filter { gone[it]?.json != added[it]?.json }.flatMap { listOfNotNull(gone[it], added[it]) }
        return changes.filter { it.previous != null && it.next != null }.flatMap { listOf(it.previous!!, it.next!!) } + moved
    }
}

internal fun freshReplica(id: String, account: String? = null) = ReplicaState(Json.objectOf("meta" to Json.Obj(buildList {
    add("replica" to Json.of(id)); add("state" to Json.of(if (account == null) "anon" else "bound"))
    add("nextN" to Json.of(1)); add("hlc" to Hlc().json); add("hlcHigh" to Stamp.UNSET.json); add("admittedHigh" to Stamp.UNSET.json)
    add("serverOffsetMs" to Json.of(0)); add("offsetSamples" to Json.array()); add("serverEpoch" to Json.Null)
    add("ackThrough" to Json.of(0)); add("authPaused" to Json.of(false)); account?.let { add("account" to Json.of(it)) }
})))

internal fun isVisible(type: TypeDef?, lattice: Lattice, texts: Map<String, TextValueState>): Boolean = when {
    type == null -> false
    type.identity == "singleton" -> true
    type.life -> lattice.life?.isAlive == true
    type.json["visibleWhen"] == null -> lattice.fields.isNotEmpty() || texts.isNotEmpty()
    else -> type.json.member("visibleWhen").arr().any { name ->
        texts[name.str()]?.let { return@any !TextWhitespace.isBlank(it.text) }
        val value = texts[name.str()]?.let { Json.of(it.text) } ?: lattice.fields[name.str()]?.value
        value != null && value !== Json.Null && value != Json.of("")
    }
}
internal data class TextValueState(val text: String, val merged: Boolean, val pending: Boolean)
