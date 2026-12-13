package works.windmill.sync.testing

import java.io.File
import works.windmill.sync.api.*
import works.windmill.sync.core.*
import works.windmill.sync.engine.*

object NetworkCorpus {
    val paths = listOf("commit/deltas.json", "commit/grouping.json", "commit/retire.json", "commit/throws.json", "hold/release.json", "hold/undo.json",
        "lineage/signin.json", "lineage/signout.json", "lineage/start.json", "pull/pages.json", "push/conform.json", "refusal/base-unknown.json",
        "refusal/fold.json", "refusal/restamp.json", "refusal/transport.json", "write/map.json", "write/scoped-predictions.json", "write/references.json", "undo/journal.json", "undo/restore.json")

    fun handlers(registry: Registry): Map<String, Handler> = paths.associateWith { handler(registry) }

    // The client-step language against a product's registry: `roadmap/client.json` runs it with roadmap's (corpus/README.md).
    fun productHandlers(root: File): Map<String, Handler> =
        mapOf("roadmap/client.json" to handler(Registry(Json.parse(File(root, "sync/roadmap.registry.json").readBytes()))))

    fun handler(registry: Registry): Handler = { input -> run(registry.forVector(input), input) }

    // A vector's `renameDeviceKeys` table as the write map's key hook (corpus/README.md "Client steps"): each `{product, type, key, to}` moves
    // the row at `key` to `to`, or drops it where `to` is null, `{from}` and `{to}` in either standing for the two ids. Without a table every
    // row keeps its key.
    fun deviceHooks(input: Json): DeviceHooks {
        val table = input["renameDeviceKeys"]?.arr() ?: return DeviceHooks.none
        return DeviceHooks(renameKey = { product, key, type, from, to ->
            fun spelled(text: String) = text.replace("{from}", from.json.str()).replace("{to}", to.json.str())
            val rule = table.firstOrNull { it.member("product").str() == product && it.member("type").str() == type && spelled(it.member("key").str()) == key }
            when {
                rule == null -> key
                rule.member("to") == Json.Null -> null
                else -> spelled(rule.member("to").str())
            }
        })
    }

    private fun run(registry: Registry, input: Json): Json {
        var wall = 0L
        var gestures = 0
        val queues = listOf("ids", "actors", "forkGuards", "draws").associateWith { input[it]?.arr().orEmpty() }
        val consumed = queues.mapValues { 0 }.toMutableMap()
        fun take(name: String): Json {
            val index = consumed.getValue(name)
            val next = queues.getValue(name).getOrNull(index) ?: error("vector exhausted $name")
            consumed[name] = index + 1
            return next
        }
        var current = input["actor"]?.str() ?: "r_aaaaaaaaaaaa"
        val clock = object : EngineClock {
            override fun now() = wall
            override fun reading() = ClockReading(wall, wall, "boot-1")
        }
        var opened: Engine? = null
        val identities = object : IdentitySource {
            override fun opaqueID(): String {
                var id: String
                do id = "g${++gestures}" while (opened?.let { ClientCorpus.carriesGesture(it.snapshot(), id) } == true)
                return id
            }
            override fun draw(bound: Int) = take("draws").long(0).toInt().also { check(it in 0 until bound) }
            override fun replicaID() = take("ids").str()
            override fun actorID() = take("actors").str()
            override fun forkGuard() = take("forkGuards").str()
        }
        val limits = ClientCorpus.limits(input)
        Engine.memory(registry, input.member("device"), clock, identities, current, limits.pushMaxBytes, deviceHooks = deviceHooks(input),
            effectMaxBytes = limits.effectMaxBytes).also { opened = it }.use { engine ->
            var lastPush: Json? = null
            var lastPull: Json? = null
            var pulledFor: String? = null
            // §2.4 Product rails: an engine start of a composition that names itself in hello waits, as the engine's stop holds, for a 200
            // hello that names it; while either holds, `push` and `pull` send nothing and answer null.
            var awaitsHello = false
            fun holdsRequests() = awaitsHello || engine.compositionStop != null
            val returns = input.member("steps").arr().map { step ->
                wall = step["deviceNow"]?.long() ?: 0
                val beforeGestures = gestures
                val beforeConsumed = consumed.toMap()
                val beforeActor = current
                val stepActor = step["actor"]?.str() ?: current
                engine.actor = stepActor
                val appVersion = step["appVersion"]?.str() ?: "1"
                val send = step["send"]?.let(::ClockReading) ?: (step["tSend"]?.long() ?: wall).let { ClockReading(it, it, "boot-1") }
                val recv = step["recv"]?.let(::ClockReading) ?: (step["tRecv"]?.long() ?: wall).let { ClockReading(it, it, "boot-1") }
                val timing = RequestTiming(send, recv)
                fun response(): SyncResponse {
                    val response = step.member("response")
                    return SyncResponse(response.member("status").long().toInt(), response["body"])
                }
                try {
                    val value = when (step.member("op").str()) {
                        "commit" -> if (step["changes"] === Json.Null) {
                            engine.commit(ScopeRef(step.member("scope"))) { null to Unit }; Json.Null
                        } else ClientCorpus.outcome(engine.commit(ScopeRef(step.member("scope")),
                            ClientCorpus.gesture(step["changes"] ?: Json.array(), step["opts"] ?: Json.objectOf())))
                        "release" -> Json.of(engine.release(step.member("localId").str()))
                        "releaseAll" -> { engine.releaseHeld(true); Json.Null }
                        "releaseDue" -> { engine.releaseHeld(); Json.Null }
                        "commitAct" -> ClientCorpus.act(engine, step).also { if (it == null || it is ActCommitOutcome.Refused) { gestures = beforeGestures; consumed.putAll(beforeConsumed) } }
                            ?.let(ClientCorpus::outcome) ?: Json.Null
                        "undo" -> Json.of(engine.cancelHeld(step.member("gestureId").str()))
                        "requestInverse" -> engine.requestInverse(step.member("actId").str(), step["slots"]?.let(ClientCorpus::undoSegments)).json
                        "readInverseResult" -> engine.readInverseResult(step.member("requestId").str()).json
                        "releaseReversibleAct" -> Json.of(engine.releaseReversibleAct(step.member("actId").str()))
                        "dismiss" -> Json.of(engine.dismissNotice(step.member("id").str()))
                        "notices" -> ClientCorpus.notices(engine, step.member("product").str())
                        "push" -> (if (!holdsRequests()) engine.nextPush(step["limit"]?.long(1)?.toInt() ?: Constants.PUSH_MAX_INTENTS) else null)
                            .also { lastPush = it } ?: Json.Null
                        // A response with no push in the vector answers one its device sent before a restart, from the active replica.
                        "pushResponse" -> engine.onPushResponse(lastPush ?: Json.objectOf("replica" to Json.of(engine.activeReplica()), "intents" to Json.array()), response(), timing,
                            step["dieAfter"]?.long(0)?.toInt() ?: Int.MAX_VALUE) ?: Json.Null
                        "hello" -> {
                            val response = response()
                            val stop = engine.onHello(response, timing)
                            if (response.status == 200 && stop == null) awaitsHello = false
                            stop?.json ?: Json.Null
                        }
                        "engineStart" -> engine.start(step["backupGuard"]).also { awaitsHello = registry.helloNamesComposition }
                        "pull" -> if (holdsRequests()) {
                            lastPull = null; pulledFor = null
                            Json.Null
                        } else {
                            val scopes = step["scopes"]?.arr()?.map(::ScopeRef) ?: engine.subscriptions(registry.products.keys.toList()).also { engine.reconcile(it) }.toList()
                            engine.pullRequest(scopes).also { lastPull = it; pulledFor = engine.activeReplica() } ?: Json.Null
                        }
                        "pullResponse" -> if (pulledFor != engine.activeReplica()) Json.Null else Json.Arr(engine.onPullResponse(
                            checkNotNull(lastPull) { "response without pull" }, response(), timing,
                            PullSlicing(step["chunk"]?.long(1)?.toInt() ?: 128, step["settle"]?.long(1)?.toInt() ?: 64,
                                step["dieAfter"]?.long(0)?.toInt() ?: Int.MAX_VALUE), appVersion))
                        "releaseJoined" -> Json.of(engine.releaseJoined(ScopeRef(step.member("scope"))))
                        "frame" -> Json.of(engine.onFrame(step.member("frame"), appVersion))
                        "subscribe" -> engine.subscribe(ScopeRef(step.member("scope")))?.let(Json::of) ?: Json.Null
                        "unsubscribe" -> { engine.unsubscribe(ScopeRef(step.member("scope"))); Json.Null }
                        "subscriptions" -> Json.Arr(engine.subscriptions(registry.products.keys.toList()).map { Json.of(it.text) })
                        "reconcile" -> {
                            engine.reconcile(step["scopes"]?.arr()?.map(::ScopeRef)?.toSet() ?: engine.subscriptions(registry.products.keys.toList()))
                            Json.Null
                        }
                        "signIn" -> engine.signIn(step.member("account").str(), step.member("holdsRecords").obj().mapValues { it.value.bool() },
                            step["decisions"]?.obj()?.mapValues { it.value.str() }.orEmpty(),
                            step["counted"]?.obj()?.mapValues { it.value.arr().map(Json::str) }.orEmpty())
                        "cancelSignIn" -> engine.cancelSignIn(step.member("account").str())
                        "signOut" -> engine.signOut(step["choice"]?.str(), step["counted"]?.arr()?.map(Json::str))
                        "discardUnsent" -> { engine.discardUnsent(step.member("replica").str()); Json.Null }
                        "reidentify" -> { engine.reidentify(); Json.Null }
                        "epochChange" -> { engine.epochChange(step.member("epoch").str()); Json.Null }
                        "anonCount" -> engine.anonCount(step.member("replica").str(), step.member("product").str())
                        "view" -> {
                            val scope = ScopeRef(step.member("scope"))
                            val shown = engine.materialized(scope, if (step.member("withHeld").bool()) ViewMode.drawn else ViewMode.stored)
                            val caps = registry.types.filter { registry.lives(it.name, scope) && it.cap != null }.map { type ->
                                type.name to Json.of(engine.read(scope) { it.stored(type.name).size })
                            }
                            Json.objectOf("records" to shown.member("records"), "capCount" to Json.Obj(caps))
                        }
                        else -> error("unsupported network vector step ${step.member("op").str()}")
                    }
                    if (engine.actor != stepActor) current = engine.actor
                    value
                } catch (_: CommitFailure) {
                    gestures = beforeGestures; consumed.putAll(beforeConsumed); current = beforeActor
                    Json.objectOf("throws" to Json.of(true))
                } catch (_: ProductHookFailure) {
                    gestures = beforeGestures; consumed.putAll(beforeConsumed); current = beforeActor
                    Json.objectOf("throws" to Json.of(true))
                } catch (_: TransitionError) {
                    gestures = beforeGestures; consumed.putAll(beforeConsumed); current = beforeActor
                    Json.objectOf("throws" to Json.of(true))
                } catch (_: JsonError) {
                    gestures = beforeGestures; consumed.putAll(beforeConsumed); current = beforeActor
                    Json.objectOf("throws" to Json.of(true))
                } finally { engine.actor = current }
            }
            return Json.Obj(buildList {
                add("returns" to Json.Arr(returns)); add("device" to engine.snapshot()); add("ended" to Json.Arr(engine.ended()))
                engine.diagnostics().takeIf { it.isNotEmpty() }?.let { add("telemetry" to Json.Arr(it)) }
                engine.events().takeIf { it.isNotEmpty() }?.let { add("events" to Json.Arr(it)) }
            })
        }
    }
}
