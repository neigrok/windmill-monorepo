package works.windmill.sync.testing

import works.windmill.sync.api.*
import works.windmill.sync.core.*
import works.windmill.sync.core.RecordID
import works.windmill.sync.core.Command
import works.windmill.sync.engine.*

// Step mode uses the engine's public API and memory store; no loop or background scheduler starts.
class SteppedEngine private constructor(private val registry: Registry, snapshot: Json?, private val draws: List<Int>, pushMaxBytes: Int,
    val clock: SimClock, private val seed: Long, private val account: String?, shared: Fleet?, rules: works.windmill.sync.modelserver.ServerRules, private val legacyDraws: Boolean,
    effectMaxBytes: Int = Constants.EFFECT_MAX_BYTES) : AutoCloseable {
    private class Fleet(val clock: SimClock, val server: ModelServerHandle, val seed: Long) {
        val devices = mutableListOf<SteppedEngine>()
        var joined = 0
    }
    constructor(registry: Registry, snapshot: Json? = null, draws: List<Int> = emptyList(), pushMaxBytes: Int = Constants.PUSH_MAX_BYTES, effectMaxBytes: Int = Constants.EFFECT_MAX_BYTES) :
        this(registry, snapshot, draws, pushMaxBytes, SimClock(), 117, "acct-1", null, works.windmill.sync.modelserver.NoServerRules(), true, effectMaxBytes)
    constructor(registry: Registry, startMs: Long, seed: Long = 1, account: String? = "acct-1", rules: works.windmill.sync.modelserver.ServerRules = works.windmill.sync.modelserver.NoServerRules()) :
        this(registry, null, emptyList(), Constants.PUSH_MAX_BYTES, SimClock(startMs), seed, account,
            null, rules, false)
    private val fleet = shared ?: Fleet(clock, ModelServerHandle(works.windmill.sync.modelserver.ModelServer(registry, rules), SimClock(clock.now())), seed)
    var now: Long get() = clock.now(); set(value) { clock.jump(value - clock.now()) }
    var gestures = 0
    var drawIndex = 0
    private var closed = false
    private val random = java.util.Random(seed)
    val engine: Engine = Engine.memory(registry, snapshot, clock, object : IdentitySource {
        override fun opaqueID(): String {
            if (!legacyDraws) return "seed-$seed-g${++gestures}"
            var id: String
            do id = "g${++gestures}" while (ClientCorpus.carriesGesture(engine.snapshot(), id))
            return id
        }
        override fun draw(bound: Int): Int {
            val index = drawIndex++
            val value = if (draws.isEmpty()) { if (legacyDraws) java.util.Random(seed + index).nextInt(bound) else random.nextInt(bound) }
                else draws.getOrNull(index) ?: error("draw-queue-exhausted")
            return value.also { require(it in 0 until bound) }
        }
    }, if (legacyDraws) "r_aaaaaaaaaaaa" else "r_${java.lang.Long.toUnsignedString(seed, 16).padStart(16, '0')}", pushMaxBytes, effectMaxBytes = effectMaxBytes)
    val replica: Replica get() = engine
    val server: ModelServerHandle get() = fleet.server
    val transport = InMemoryTransport(fleet.server, clock)
    private var steps: EngineSteps? = null
    init {
        fleet.joined++; fleet.devices.add(this)
        if (!legacyDraws) steps = EngineIntegration.factory.create(engine, transport, clock).also { it.start(account) }
    }
    fun device(): SteppedEngine {
        check(!closed)
        return SteppedEngine(registry, null, emptyList(), Constants.PUSH_MAX_BYTES, clock, fleet.seed + fleet.joined, account, fleet, works.windmill.sync.modelserver.NoServerRules(), false)
    }
    fun senderStep(): Boolean = (steps ?: error(EngineIntegration.waitsFor)).senderStep()
    fun pullerStep(): Boolean = (steps ?: error(EngineIntegration.waitsFor)).pullerStep()
    fun sync() {
        check(!closed)
        val active = fleet.devices.filter { !it.closed }
        check(active.all { it.steps != null }) { EngineIntegration.waitsFor }
        repeat(10_000) {
            var moved = false
            for (device in active) {
                moved = device.steps!!.senderStep() || moved
                moved = device.steps!!.pullerStep() || moved
            }
            if (!moved) return
        }
        error("step-mode-did-not-quiesce")
    }
    fun advance(ms: Long) { check(!closed); clock.advance(ms); if (fleet.server.clock !== clock) fleet.server.clock.advance(ms); fleet.devices.filter { !it.closed }.forEach { it.engine.releaseHeld() } }
    fun leave() { check(!closed); (steps ?: error(EngineIntegration.waitsFor)).leave() }
    fun failNextCommit() = engine.failNextCommit()
    fun drawn(scope: ScopeRef, type: String) = engine.read(scope) { it.drawn(type) }
    fun stored(scope: ScopeRef, type: String) = engine.read(scope) { it.stored(type) }
    fun drawn(scope: ScopeRef, type: String, field: String, id: RecordID) = engine.read(scope) { it.drawn(type, field, id) }
    fun stored(scope: ScopeRef, type: String, field: String, id: RecordID) = engine.read(scope) { it.stored(type, field, id) }
    fun notices(product: String): List<Notice> {
        val snapshot = engine.snapshot()
        val active = snapshot.member("active")
        val replica = snapshot.member("replicas").arr().single { it.member("meta").member("replica") == active }
        fun content(json: Json): NoticeContent = NoticeContent(json["d"]?.arr()?.map(::Delta).orEmpty(), json["cmd"]?.let(::Command), json["dependents"]?.arr()?.map(::content).orEmpty())
        return replica["notices"]?.arr().orEmpty().map { json ->
            val scope = ScopeRef(json.member("scope"))
            Notice(json.member("id").str(), registry.product(scope)!!, scope, RefusalCode(json.member("code").str()), json["detail"], content(json.member("content")), json.member("at").long(), json["dismissed"]?.bool() ?: false)
        }.filter { it.product == product && !it.isDismissed }
    }
    fun undoOffers() = engine.undoOffers()
    fun skewRefusals() = (steps ?: error(EngineIntegration.waitsFor)).skewRefusals()
    override fun close() {
        if (closed) return
        closed = true
        try { steps?.close() } finally {
            transport.close(); engine.close()
            if (fleet.devices.all { it.closed }) { clock.close(); fleet.server.clock.close() }
        }
    }
}

object ClientCorpus {
    // Client files that run what the JS reference alone holds as pure steps (corpus/README.md, engine.md §11.1). This engine is alone on
    // its store; it claims them with the client library (docs/foundation/sync-client.md §12).
    val pending = mapOf(
        "lineage/signout-session.json" to "§2.5 A shared store: this engine keeps an open sign-out in memory, and the steps beginSignOut, flushSignOut and cancelSignOut are not in its runner",
        "lineage/session.json" to "§2.5 A host's variants: DeviceMeta.session is the browser's form, and this store keeps pendingSignIn",
        "lineage/binding.json" to "§7.12: this engine's binding names a seat key held in memory and is not read from the store",
        "refusal/server-wait.json" to "§7.4 The server's wait: this engine keeps the wait in memory and stores no pushRetryAt",
        "refusal/upgrade.json" to "§2.5 A shared store: this engine keeps the upgrade stop in memory and stores no DeviceMeta.upgradeStop",
        "refusal/undecodable.json" to "§2.5 A stored row that does not decode: this engine holds neither rule yet",
        "write/push-answers.json" to "§7.4 A product's hook: this engine takes hooks as callbacks (DeviceHooks) and its runner reads no pushAnswers table",
    )
    // A vector's next gesture id passes over every id an outbox entry, a notice, a reversible act, an inverse request or a cancellation of
    // the device already carries (corpus/README.md).
    fun carriesGesture(device: Json, gestureId: String): Boolean = device.member("replicas").arr().any { replica ->
        replica["outbox"]?.arr().orEmpty().any { it.member("gestureId").str() == gestureId } ||
            replica["notices"]?.arr().orEmpty().any { (it["id"] as? Json.Str)?.value?.removePrefix("notice:")?.substringBeforeLast('/') == gestureId } ||
            replica["journal"]?.arr().orEmpty().any { it.member("actId").str() == gestureId } ||
            replica["inverses"]?.arr().orEmpty().any { it.member("requestId").str() == gestureId || it.member("inverseActId").str() == gestureId } ||
            replica["cancellations"]?.arr().orEmpty().any { it.member("inverseActId").str() == gestureId }
    }
    // A `notices` step: the product's notices as the engine reads them, each in its stored form, and the count it could not decode.
    fun notices(engine: Engine, product: String): Json {
        fun content(content: NoticeContent): Json = Json.Obj(buildList {
            content.scope?.let { add("scope" to it.json) }
            if (content.deltas.isNotEmpty()) add("d" to Json.Arr(content.deltas.map(Delta::json)))
            content.command?.let { add("cmd" to it.json) }
            content.predictions?.let { add("predictions" to Json.Arr(it.map(ScopedDeltas::json))) }
            if (content.dependents.isNotEmpty()) add("dependents" to Json.Arr(content.dependents.map(::content)))
        })
        val read = engine.readNotices(product)
        return Json.objectOf("notices" to Json.Arr(read.notices.map { notice -> Json.Obj(buildList {
            add("id" to Json.of(notice.id)); add("scope" to notice.scope.json); add("code" to Json.of(notice.code.text))
            notice.detail?.let { add("detail" to it) }
            add("content" to content(notice.content)); add("at" to Json.of(notice.at))
        }) }), "unread" to Json.of(read.unread))
    }
    // A `commitAct` step: its segments, each a scope's gesture, and the act's options (`undo`, K-3's opt-in).
    fun act(engine: Engine, step: Json): ActCommitOutcome? {
        val segments = step["segments"]?.orNull()?.arr()?.map { item -> ScopedGesture(ScopeRef(item.member("scope")), gesture(item["changes"] ?: Json.array(), item["opts"] ?: Json.objectOf())) }
        val opts = step["opts"] ?: Json.objectOf()
        opts.expectKeys(emptyList(), listOf("undo"))
        val undo = opts["undo"]?.let { undo ->
            undo.expectKeys(listOf("version", "segments"), listOf("local"))
            if (undo.member("version") != Json.of(1)) throw CommitFailure.malformed("undo-version")
            undoSegments(undo.member("segments"))
        }
        val undoLocal = opts["undo"]?.get("local")?.arr()?.map { it.str() }.orEmpty()
        return engine.commitAct({ segments?.let { ActRequest(it.map { item -> item.scope }, it.any { item -> item.gesture.hold }, undo = undo, undoLocal = undoLocal) } to segments },
            { values, index, _ -> values!![index].gesture }).first
    }
    // `[{index, recipes, local?}]`: an act's Undo segments, or a Redo's explicit slots by source ordinal with the device rows they write.
    fun undoSegments(json: Json): List<UndoSegment> = json.arr().map { segment ->
        segment.expectKeys(listOf("index", "recipes"), listOf("local"))
        UndoSegment(segment.member("index").long(0).toInt(), segment.member("recipes").arr().map(UndoRecipe::read),
            segment["local"]?.obj()?.map { (key, value) -> DeviceWrite(key, value.takeIf { it != Json.Null }) }.orEmpty())
    }
    fun handlers(probe: Registry): Map<String, Handler> {
        val paths = listOf("commit/acts.json", "commit/ids.json", "commit/guards.json", "commit/supersede.json")
        return paths.associateWith { { input: Json -> steps(probe, input) } } + mapOf(
            "view/drawn.json" to { input: Json -> view(probe, input, ViewMode.drawn) },
            "view/stored.json" to { input: Json -> view(probe, input, ViewMode.stored) },
            "refs/traversal.json" to { input: Json -> traversal(probe, input) })
    }
    fun change(json: Json, prediction: Boolean = false): Change {
        val type = json.member("t").str()
        val op = json.member("op").str()
        val values = json["f"]?.obj().orEmpty()
        val serials = if (prediction) json["v"]?.orNull()?.obj().orEmpty() else emptyMap()
        val texts = json["x"]?.obj()?.mapValues { (_, value) ->
            if (value is Json.Str) TextEdit(value.value) else TextEdit(value.member("text").str(), value["from"]?.str())
        }.orEmpty()
        val anchor = json["anchor"]?.let { OrderAnchor(it.member("field").str(), it.member("below").orNull()?.let(::RecordID)) }
        if (op == "create") return Change.create(type, json["id"]?.let { NewID.Given(RecordID(it)) } ?: json["label"]?.let { NewID.Derived(it.str()) } ?: NewID.Minted, values, texts, anchor).copy(serials = serials)
        val id = RecordID(json.member("id"))
        val operation = when (op) {
            "update" -> Change.Operation.Update(id); "delete" -> Change.Operation.Delete(id); "revive" -> Change.Operation.Revive(id)
            "put" -> Change.Operation.Put(id, json["present"]?.bool() ?: if (prediction) null else true); "write" -> Change.Operation.Write(id); "move" -> Change.Operation.Move(id)
            else -> throw CommitFailure.malformed("operation")
        }
        return Change(type, operation, values, texts, anchor, serials)
    }
    fun gesture(changes: Json, opts: Json = Json.objectOf()): Gesture = Gesture(changes.arr().map(::change),
        opts["atomic"]?.bool() ?: false, opts["hold"]?.bool() ?: false,
        opts["guard"]?.arr()?.map { RegisterRef(it.member("t").str(), RecordID(it.member("id")), it.member("field").str()) }.orEmpty(),
        opts["retire"]?.arr()?.map { RecordRef(it.member("t").str(), RecordID(it.member("id"))) }.orEmpty(),
        opts["supersede"]?.arr()?.map { it.str() }.orEmpty(), opts["cmd"]?.let(::Command),
        opts["predict"]?.arr()?.map { change(it, prediction = true) }.orEmpty(), opts["local"]?.obj()?.map { DeviceWrite(it.key, it.value.orNull()) }.orEmpty(), opts["gestureId"]?.str(),
        scopedPredict = opts["scopedPredict"]?.arr()?.map { group ->
            group.expectKeys(listOf("scope", "changes"))
            ScopedPrediction(ScopeRef(group.member("scope")), group.member("changes").arr().map { change(it, prediction = true) })
        })
    // A vector's `limits` shrink the constants a client runner can configure; naming any other fails the vector (corpus/README.md).
    data class Limits(val pushMaxBytes: Int, val effectMaxBytes: Int)
    fun limits(input: Json): Limits {
        val limits = input["limits"] ?: Json.objectOf()
        limits.expectKeys(emptyList(), listOf("PUSH_MAX_BYTES", "EFFECT_MAX_BYTES"))
        return Limits(limits["PUSH_MAX_BYTES"]?.long(1)?.toInt() ?: Constants.PUSH_MAX_BYTES, limits["EFFECT_MAX_BYTES"]?.long(1)?.toInt() ?: Constants.EFFECT_MAX_BYTES)
    }
    fun outcome(result: CommitOutcome): Json = when (result) {
        is CommitOutcome.Committed -> Json.Obj(buildList {
            add("localIds" to Json.Arr(result.receipt.localIds.map(Json::of))); add("retired" to Json.Arr(result.receipt.retired.map(Json::of))); add("stamp" to result.receipt.stamp.json)
            if (result.receipt.superseded.isNotEmpty()) add("superseded" to Json.Arr(result.receipt.superseded.map(Json::of)))
        })
        is CommitOutcome.Refused -> Json.Obj(buildList { add("refused" to Json.of(result.code.text)); result.detail?.let { add("detail" to it) } })
    }
    fun outcome(result: ActCommitOutcome): Json = when (result) {
        is ActCommitOutcome.Refused -> Json.Obj(buildList {
            add("refused" to Json.of(result.code.text)); add("segment" to Json.of(result.segment)); result.detail?.let { add("detail" to it) }
        })
        is ActCommitOutcome.Committed -> result.receipt.let { receipt -> Json.objectOf(
            "gestureId" to Json.of(receipt.gestureId), "segments" to Json.Arr(receipt.segments.map { item -> Json.objectOf(
                "scope" to item.scope.json, "stamp" to (item.stamp?.json ?: Json.Null), "localIds" to Json.Arr(item.localIds.map(Json::of)),
                "ids" to Json.Arr(item.ids.map { it?.json ?: Json.Null })) }),
            "retired" to Json.Arr(receipt.retired.map(Json::of)), "superseded" to Json.Arr(receipt.superseded.map(Json::of)),
            "releaseAt" to (receipt.releaseAt?.let(Json::of) ?: Json.Null)) }
    }
    fun steps(registry: Registry, input: Json): Json {
        val limits = limits(input)
        SteppedEngine(registry, input.member("device"), input["draws"]?.arr()?.map { it.long().toInt() }.orEmpty(), limits.pushMaxBytes, limits.effectMaxBytes).use { stepped ->
            val results = input.member("steps").arr().map { step ->
                stepped.now = step["deviceNow"]?.long() ?: 0
                val beforeGesture = stepped.gestures; val beforeDraw = stepped.drawIndex
                try {
                    when (step.member("op").str()) {
                        "commit" -> if (step["changes"] === Json.Null) {
                            stepped.engine.commit(ScopeRef(step.member("scope"))) { null to Unit }; Json.Null
                        } else outcome(stepped.engine.commit(ScopeRef(step.member("scope")), gesture(step["changes"] ?: Json.array(), step["opts"] ?: Json.objectOf())))
                        "commitAct" -> {
                            val result = act(stepped.engine, step)
                            if (result == null || result is ActCommitOutcome.Refused) { stepped.gestures = beforeGesture; stepped.drawIndex = beforeDraw }
                            result?.let(::outcome) ?: Json.Null
                        }
                        "undo" -> Json.of(stepped.engine.cancelHeld(step.member("gestureId").str()))
                        "releaseAll" -> { stepped.engine.releaseHeld(true); Json.Null }
                        "releaseDue" -> { stepped.engine.releaseHeld(); Json.Null }
                        "release" -> Json.of(stepped.engine.release(step.member("localId").str()))
                        "dismiss" -> Json.of(stepped.engine.dismissNotice(step.member("id").str()))
                        "view" -> {
                            val scope = ScopeRef(step.member("scope"))
                            val shown = stepped.engine.materialized(scope, if (step.member("withHeld").bool()) ViewMode.drawn else ViewMode.stored)
                            val caps = registry.types.filter { registry.lives(it.name, scope) && it.cap != null }.map { type ->
                                type.name to Json.of(stepped.engine.read(scope) { it.stored(type.name).size })
                            }
                            Json.objectOf("records" to shown.member("records"), "capCount" to Json.Obj(caps))
                        }
                        else -> error("unimplemented client step: ${step.member("op").str()}")
                    }
                } catch (_: CommitFailure) {
                    stepped.gestures = beforeGesture; stepped.drawIndex = beforeDraw
                    Json.objectOf("throws" to Json.of(true))
                } catch (_: TransitionError) {
                    stepped.gestures = beforeGesture; stepped.drawIndex = beforeDraw
                    Json.objectOf("throws" to Json.of(true))
                }
            }
            return Json.objectOf("returns" to Json.Arr(results), "device" to stepped.engine.snapshot(), "ended" to Json.Arr(stepped.engine.ended()))
        }
    }
    // The compiled traversal of one holder: every identity it resolves before any map, then the holder after each map in order.
    fun traversal(registry: Registry, input: Json): Json {
        val references = registry.references
        val scope = ScopeRef(input.member("scope"))
        val record = input["record"]
        var holder = record ?: input.member("cmd")
        val leaves = if (record != null) references.recordLeaves(record.member("t").str()) else references.commandLeaves(holder.member("name").str())
        val found = references.resolve(leaves, holder, scope).map { Json.objectOf("role" to Json.of(it.leaf.role.name), "scope" to it.scope.json,
            "t" to Json.of(it.key.type), "id" to it.key.id.json) }.sortedWith { a, b -> compareBytes(a.jcs, b.jcs) }
        for (mappings in input.member("maps").arr()) {
            val map = RecordMap(registry, mappings.arr().map(::Mapping))
            holder = if (record != null) references.remapRecord(scope, holder, map) else references.remapCommand(scope, holder, map)
        }
        return Json.objectOf("references" to Json.Arr(found), "after" to holder)
    }
    fun view(registry: Registry, input: Json, mode: ViewMode): Json {
        val replica = input.member("replica")
        val device = Json.objectOf("active" to replica.member("meta").member("replica"), "replicas" to Json.array(replica))
        SteppedEngine(registry, device).use { stepped ->
            val scope = ScopeRef(input.member("scope"))
            val view = stepped.engine.materialized(scope, mode)
            if (mode == ViewMode.drawn) return view
            val caps = registry.types.filter { registry.lives(it.name, scope) && it.cap != null }.map { type ->
                type.name to Json.of(stepped.engine.read(scope) { it.stored(type.name).count { row -> row.isVisible } })
            }
            return Json.Obj(view.obj().toList() + ("capCount" to Json.Obj(caps)))
        }
    }
}
