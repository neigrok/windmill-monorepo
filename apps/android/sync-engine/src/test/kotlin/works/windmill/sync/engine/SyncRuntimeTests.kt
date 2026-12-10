package works.windmill.sync.engine

import java.io.File
import kotlin.concurrent.withLock
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Assert.*
import org.junit.Test
import works.windmill.sync.api.*
import works.windmill.sync.core.*
import works.windmill.sync.core.Command
import works.windmill.sync.core.RecordID

class SyncRuntimeTests {
    private val registry = Registry(Json.parse(File(System.getProperty("windmill.contract"), "sync/probe.registry.json").readBytes()))
    private val product = ScopeRef.product("probe")

    private class Tokens : SessionTokens {
        val values = ConcurrentHashMap<String, String>()
        var failSave = false
        var failDelete = false
        @Volatile var failToken = false
        // The next read fails, whoever reads; the reads after it do not.
        val failNextToken = AtomicBoolean(false)
        val reads = AtomicInteger()
        override fun token(account: String): String? {
            reads.incrementAndGet()
            return if (failToken || failNextToken.getAndSet(false)) error("secret-token/private-content") else values[account]
        }
        @Volatile var saved: () -> Unit = {}
        override fun save(account: String, token: String) { if (failSave) error("secret-token/private-content"); values[account] = token; saved() }
        override fun delete(account: String) { if (failDelete) error("secret-token/private-content"); values.remove(account) }
        override fun accounts() = values.keys.toSet()
    }
    private class Identities(private val drawn: (Int) -> Int = { 0 }) : IdentitySource {
        val bounds = CopyOnWriteArrayList<Int>()
        private var gestures = 0
        private var replicas = 0
        private var actors = 0
        private var guards = 0
        override fun opaqueID() = "g${++gestures}"
        override fun draw(bound: Int): Int { bounds.add(bound); return drawn(bound) }
        override fun replicaID() = "rp_${(++replicas).toString(16).padStart(32, '0')}"
        override fun actorID() = "r_${(++actors).toString(16).padStart(12, '0')}"
        override fun forkGuard() = "fg_${++guards}"
    }
    private class Clock : EngineClock {
        @Volatile var wall = 5_000L
        @Volatile var fixedMono: Long? = null
        @Volatile var beforeReading: () -> Unit = {}
        override fun now() = wall
        override fun reading(): ClockReading { beforeReading(); return ClockReading(wall, fixedMono ?: wall, "boot-1") }
    }
    // Time the test moves: an engine sleep ends once the clock has passed its end. The clock moves only to the end of a sleep
    // the test names, once that sleep is pending, so each step lands exactly where the engine scheduled it.
    private class VirtualTime(private val clock: Clock) : EngineSleeper {
        // A sleep, by the worker that sleeps it: the runtime names each worker's coroutine for its operation.
        private class Sleep(val worker: String?, val ms: Long, val until: Long) { val woken = CompletableDeferred<Unit>() }
        private val sleeping = CopyOnWriteArrayList<Sleep>()
        private val started = CopyOnWriteArrayList<Sleep>()
        override suspend fun sleep(ms: Long) {
            val sleep = Sleep(currentCoroutineContext()[CoroutineName]?.name, ms, clock.wall + ms)
            started.add(sleep); sleeping.add(sleep)
            try { sleep.woken.await() } finally { sleeping.remove(sleep) }
        }
        // How many sleeps `worker` has begun: once it sleeps, a higher count later shows it has woken and slept again.
        fun begun(worker: EngineOperation) = started.count { it.worker == worker.name }
        // How many turns `worker` has ended: each ends as its one-second rest begins, and a request's deadline it sleeps ends none.
        fun turnsEnded(worker: EngineOperation) = started.count { it.worker == worker.name && it.ms == 1_000L }
        // Waits for a pending sleep of exactly `ms`, and answers when it ends.
        suspend fun pending(ms: Long): Long = withTimeout(2_000) {
            var found = sleeping.firstOrNull { it.ms == ms }
            while (found == null) { delay(2); found = sleeping.firstOrNull { it.ms == ms } }
            found.until
        }
        // Moves the clock to the end of the pending sleep of `ms`, and wakes every sleep due by then.
        suspend fun passSleep(ms: Long) {
            clock.wall = pending(ms)
            sleeping.filter { it.until <= clock.wall }.forEach { it.woken.complete(Unit) }
        }
        // `worker`'s wait between its turns, a second, begun since the clock last moved; a request's deadline it sleeps is not one.
        private fun resting(worker: EngineOperation) = sleeping.firstOrNull { it.worker == worker.name && it.ms == 1_000L && it.until > clock.wall }
        // Whether `worker` has ended its turn.
        fun rests(worker: EngineOperation) = resting(worker) != null
        // Whether `worker` waits on a sleep of `ms`.
        fun waits(worker: EngineOperation, ms: Long) = sleeping.any { it.worker == worker.name && it.ms == ms }
        // Moves the clock to the end of `worker`'s wait, once it rests, and wakes every sleep due by then.
        suspend fun turn(worker: EngineOperation) {
            clock.wall = withTimeout(2_000) {
                var found = resting(worker)
                while (found == null) { delay(2); found = resting(worker) }
                found.until
            }
            sleeping.filter { it.until <= clock.wall }.forEach { it.woken.complete(Unit) }
        }
    }
    private class Push(val request: Json, val token: String) {
        val answer = CompletableDeferred<Reply<SyncResponse>>()
        val cancelled = CompletableDeferred<Unit>()
    }
    private class Pull(val request: Json, val token: String?) {
        val answer = CompletableDeferred<Reply<SyncResponse>>()
        val cancelled = CompletableDeferred<Unit>()
    }
    private class Socket : LiveConnection {
        val closed = CompletableDeferred<Unit>()
        private val closing = AtomicBoolean(false)
        val frames = Channel<Json>(Channel.UNLIMITED)
        val sends = CopyOnWriteArrayList<Json>()
        var stallSend = false
        val sending = CompletableDeferred<Unit>()
        val sendCancelled = CompletableDeferred<Unit>()
        override suspend fun send(request: Json) {
            check(!closing.get()); sends.add(request); sending.complete(Unit)
            if (stallSend) try { awaitCancellation() }
                catch (cancelled: CancellationException) { sendCancelled.complete(Unit); throw cancelled }
        }
        override suspend fun receive() = frames.receiveCatching().let { it.exceptionOrNull()?.let { failure -> throw failure }; it.getOrNull() }
        override fun close() { if (closing.compareAndSet(false, true)) { frames.close(); closed.complete(Unit) } }
        fun fail() { if (closing.compareAndSet(false, true)) { frames.close(LiveEnded("live-failed")); closed.complete(Unit) } }
    }
    private class Transport : SyncTransport {
        val pushes = Channel<Push>(Channel.UNLIMITED)
        val pulls = Channel<Pull>(Channel.UNLIMITED)
        var controlPulls = false
        val pulling = AtomicInteger()
        val opening = AtomicInteger()
        val activePushes = AtomicInteger()
        val maximumPushes = AtomicInteger()
        @Volatile var failPush = false
        @Volatile var failPull = false
        val pushing = AtomicInteger()
        val opened = CompletableDeferred<Socket>()
        var liveAnswer: CompletableDeferred<Reply<LiveConnection>>? = null
        val hellos = Channel<String?>(Channel.UNLIMITED)
        var holdsRecords = false
        var schema = 2L
        // The account the server answers a token as: the name after "token:", unless a test names the account every token is.
        @Volatile var account: String? = null
        @Volatile var helloAnswer: CompletableDeferred<Reply<SyncResponse>>? = null
        @Volatile var refuseReopen = false
        @Volatile var liveRefusal: SyncResponse? = null
        @Volatile var freshSockets = false
        val socket = Socket()
        val sockets = CopyOnWriteArrayList<Socket>()
        override suspend fun hello(token: String?): Reply<SyncResponse> {
            // Taken before the hello is announced: a test that saw it and set the next answer has not changed this one's.
            val answer = helloAnswer
            hellos.send(token)
            return answer?.await() ?: Reply.Answer(SyncResponse(200, Json.objectOf(
                "serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"), "as" to ((account ?: token?.removePrefix("token:"))?.let(Json::of) ?: Json.Null),
                "schema" to Json.of(schema), "minSchema" to Json.of(2), "holdsRecords" to Json.objectOf("probe" to Json.of(holdsRecords)))))
        }
        override suspend fun push(request: Json, token: String): Reply<SyncResponse> {
            pushing.incrementAndGet()
            val count = activePushes.incrementAndGet()
            maximumPushes.updateAndGet { maxOf(it, count) }
            val push = Push(request, token)
            try {
                if (failPush) throw java.io.IOException("push failed")
                pushes.send(push)
                return push.answer.await()
            }
            catch (cancelled: CancellationException) { push.cancelled.complete(Unit); throw cancelled }
            finally { activePushes.decrementAndGet() }
        }
        override suspend fun pull(request: Json, token: String?): Reply<SyncResponse> {
            pulling.incrementAndGet()
            if (failPull) throw java.io.IOException("pull failed")
            if (controlPulls) {
                val pull = Pull(request, token)
                try { pulls.send(pull); return pull.answer.await() }
                catch (cancelled: CancellationException) { pull.cancelled.complete(Unit); throw cancelled }
            }
            return Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to ((account ?: token?.removePrefix("token:"))?.let(Json::of) ?: Json.Null), "pages" to Json.array())))
        }
        override suspend fun openLive(token: String): Reply<LiveConnection> {
            // Taken before the open is counted: a test that saw it and set the next answer has not changed this one's.
            val answer = liveAnswer; val refusal = liveRefusal
            opening.incrementAndGet()
            answer?.let { return it.await() }
            refusal?.let { return Reply.Failed(it) }
            if (refuseReopen && opened.isCompleted) return Reply.Unreachable
            if (freshSockets) return Reply.Answer(Socket().also(sockets::add))
            opened.complete(socket); return Reply.Answer(socket)
        }
    }
    private inner class Fixture(bound: Boolean = true, snapshot: Json? = null,
        sleeper: EngineSleeper = object : EngineSleeper { override suspend fun sleep(ms: Long) = awaitCancellation() },
        pendingDeviceWork: PendingDeviceWork = { _, _ -> emptyList() },
        registry: Registry = this@SyncRuntimeTests.registry, activityAllowed: () -> Boolean = { true },
        signOutDrainAllowed: () -> Boolean = activityAllowed, draw: (Int) -> Int = { 0 }, val clock: Clock = Clock(),
        intentResultWrites: IntentResultDeviceWrites = { _, _, _, _, _ -> emptyList() }, pushMaxBytes: Int = Constants.PUSH_MAX_BYTES) : AutoCloseable {
        val events = CopyOnWriteArrayList<EngineEvent>()
        val tokens = Tokens()
        val identities = Identities(draw)
        val engine = Engine.memory(registry, snapshot, clock, identities, "r_aaaaaaaaaaaa", pushMaxBytes = pushMaxBytes, telemetry = EngineTelemetry { events.add(it) },
            deviceHooks = DeviceHooks(intentResultWrites = intentResultWrites, pendingWork = pendingDeviceWork))
        val transport = Transport()
        val runtime = SyncRuntime(engine, transport, tokens, "1", sleeper, listOf("probe"), activityAllowed = activityAllowed, signOutDrainAllowed = signOutDrainAllowed)
        init { if (bound) tokens.save("A", "token:A"); if (bound && snapshot == null) engine.signIn("A", mapOf("probe" to false)) }
        fun create(held: Boolean = false) = engine.commit(product, Gesture(listOf(Change.create("card", NewID.Given(RecordID("card0001")),
            mapOf("title" to Json.of("Title")))), hold = held))
        suspend fun push() = withTimeout(2_000) { transport.pushes.receive() }
        suspend fun pull() = withTimeout(2_000) { transport.pulls.receive() }
        override fun close() { runtime.close(); engine.close() }
    }
    private fun ok(request: Json, account: String = "A") = Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000),
        "epoch" to Json.of("ep-1"), "as" to Json.of(account), "lastN" to request.member("intents").arr().last().member("n"),
        "results" to Json.Arr(request.member("intents").arr().map { Json.objectOf("n" to it.member("n"), "s" to Json.of("ok"), "seq" to Json.of(1)) }))))
    private fun helloResponse(account: String = "A", schema: Long = 6) = Reply.Answer(SyncResponse(200, Json.objectOf(
        "serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"), "as" to Json.of(account), "schema" to Json.of(schema),
        "minSchema" to Json.of(2), "holdsRecords" to Json.objectOf("probe" to Json.of(false)))))
    // The time, from its call, of each attempt `worker` made while the clock moved from one of its turns to the next for 15 s. Each turn
    // ends once the worker rests again, `answer` answering what the turn sent meanwhile; the call's own turn waits for `first` attempts too.
    private suspend fun cadence(time: VirtualTime, clock: Clock, worker: EngineOperation, attempts: () -> Int, first: Int = 1,
        answer: () -> Unit = {}): List<Long> {
        val start = clock.wall
        val times = mutableListOf<Long>()
        until { answer(); attempts() >= first && time.rests(worker) }
        while (true) {
            repeat(attempts() - times.size) { times.add(clock.wall - start) }
            if (clock.wall - start >= 15_000) return times
            time.turn(worker)
            until { answer(); time.rests(worker) }
        }
    }
    private suspend fun until(body: () -> Boolean) = withTimeout(2_000) { while (!body()) delay(5) }
    private suspend fun <T> settles(expected: T, actual: () -> T) { withTimeoutOrNull(2_000) { while (actual() != expected) delay(5) }; assertEquals(expected, actual()) }
    private val upgradeRequired = SyncResponse(426, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"), "error" to Json.of("upgrade-required")))

    @Test fun freshnessRequiresClockSampleCompletedPullAndActualLiveScope() = runBlocking {
        Fixture().use { fixture ->
            fixture.clock.wall = 9_000
            fixture.transport.controlPulls = true
            val handshake = CompletableDeferred<Reply<LiveConnection>>()
            fixture.transport.liveAnswer = handshake
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            fixture.runtime.enter()
            val pull = fixture.pull()
            until { fixture.transport.opening.get() == 1 }
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            pull.answer.complete(pages(pull.request, more = false))
            until { fixture.runtime.pulls.value.caughtUp == 1L }
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            handshake.complete(Reply.Answer(fixture.transport.socket))
            until { fixture.runtime.freshness(product).syncLive }
            assertEquals(SyncFreshness(true, 5_000), fixture.runtime.freshness(product))
            fixture.clock.wall += 100
            assertEquals(SyncFreshness(true, 5_100), fixture.runtime.freshness(product))
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(ScopeRef.tree("unfollowed")))
            fixture.runtime.connectivity(false)
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
        }
    }

    @Test fun freshnessRejectsClockJumpsAuthPauseAndTheSeatFence() = runBlocking {
        val permitted = AtomicBoolean(true)
        Fixture(activityAllowed = permitted::get).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            pull.answer.complete(pages(pull.request, more = false))
            until { fixture.runtime.freshness(product).syncLive }
            permitted.set(false)
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            permitted.set(true)
            fixture.engine.write(EngineOperation.lifecycle) { it.meta = it.meta.with("authPaused" to Json.of(true)) }
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            fixture.engine.write(EngineOperation.lifecycle) { it.meta = it.meta.with("authPaused" to Json.of(false)) }
            fixture.clock.fixedMono = fixture.clock.wall
            fixture.clock.wall += 600_000
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
            fixture.runtime.close()
            assertEquals(SyncFreshness(false, null), fixture.runtime.freshness(product))
        }
    }

    @Test fun pendingDiscardDoesNotLaunchPruneReleaseOrSendBeforeExactRecovery() = runBlocking {
        val permitted = AtomicBoolean(false)
        Fixture(activityAllowed = permitted::get).use { fixture ->
            fixture.tokens.save("older-account", "older-token")
            fixture.create(held = true)
            fixture.clock.wall = 100_000
            var guardReads = 0
            val guard = object : ForkGuardStore {
                override fun load(): String? { guardReads++; return null }
                override fun save(value: String) = Unit
            }
            val before = fixture.engine.snapshot()
            fixture.runtime.launch(guard)
            fixture.runtime.connectivity(true)
            fixture.runtime.enter()
            assertFalse(fixture.runtime.senderStep(leaving = true))
            delay(50)
            assertEquals(before, fixture.engine.snapshot())
            assertEquals(0, guardReads)
            assertEquals(mapOf("A" to "token:A", "older-account" to "older-token"), fixture.tokens.values.toMap())
            assertEquals("held", fixture.engine.device.current().entries().single().state)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            val recovery = fixture.runtime.signOut()
            assertEquals("A", recovery.account)
            assertEquals(1, recovery.unsent)
            recovery.finish(SignOutChoice.discard)
            assertEquals("anon", fixture.engine.device.current().state)
            assertTrue(fixture.engine.dormantReplicas().isEmpty())
            assertNull(fixture.tokens.token("A"))
            assertEquals("older-token", fixture.tokens.token("older-account"))
        }
    }

    @Test fun cancellingAHoldResumesOnlyAfterLatestOnlineAndForegroundStateAreApplied() = runBlocking {
        val permitted = AtomicBoolean(false)
        Fixture(activityAllowed = permitted::get).use { fixture ->
            fixture.create()
            val question = fixture.runtime.signOut()
            fixture.runtime.enter()
            fixture.runtime.connectivity(true)
            question.cancel()
            permitted.set(true)
            fixture.runtime.connectivity(false)
            assertFalse(fixture.runtime.senderStep())
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fixture.runtime.connectivity(true)
            assertFalse(fixture.runtime.senderStep())
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fixture.runtime.enter()
            val push = fixture.push()
            assertEquals("token:A", push.token)
            push.answer.complete(ok(push.request))
            until { fixture.engine.device.current().entries().all { it.state != "sent" } }
        }
    }

    @Test fun explicitPreparationDrainsBeforeCountingButDurableRecoveryNeverFlushes() = runBlocking {
        val durable = AtomicBoolean(false)
        Fixture(activityAllowed = { false }, signOutDrainAllowed = { !durable.get() }).use { fixture ->
            fixture.create()
            assertFalse(fixture.runtime.senderStep(leaving = true))
            val preparing = async { fixture.runtime.signOut() }
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            val prepared = preparing.await()
            assertEquals(0, prepared.unsent)
            prepared.cancel()
            fixture.engine.commit(product, Gesture(listOf(Change.create("card", NewID.Given(RecordID("card0002")), mapOf("title" to Json.of("Another"))))))
            durable.set(true)
            val before = fixture.engine.device.current().entries().map { it.json }
            val recovery = fixture.runtime.signOut()
            assertEquals(1, recovery.unsent)
            assertEquals(before, fixture.engine.device.current().entries().map { it.json })
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            recovery.finish(SignOutChoice.discard)
            assertTrue(fixture.engine.dormantReplicas().isEmpty())
        }
    }

    @Test fun aDelayedPullCannotApplyOrStartAnotherBatchAfterTheFenceCloses() = runBlocking {
        val permitted = AtomicBoolean(true)
        Fixture(bound = false, activityAllowed = permitted::get).use { fixture ->
            fixture.transport.controlPulls = true
            repeat(Constants.PULL_MAX_SCOPES + 1) { fixture.engine.subscribe(ScopeRef.tree("b_${(it + 1).toString().padStart(8, '0')}")) }
            fixture.runtime.enter()
            val pull = fixture.pull()
            assertEquals(Constants.PULL_MAX_SCOPES, pull.request.member("scopes").arr().size)
            permitted.set(false)
            val before = fixture.engine.snapshot()
            pull.answer.complete(Reply.Failed(upgradeRequired))
            assertFalse(fixture.runtime.pullerStep())
            assertFalse(fixture.runtime.upgradeRequired)
            assertEquals(before, fixture.engine.snapshot())
            assertEquals(1, fixture.transport.pulling.get())
            assertTrue(fixture.transport.pulls.tryReceive().isFailure)
        }
    }

    @Test fun aDelayedLiveHandshakeIsClosedWithoutProcessingAfterTheFenceCloses() = runBlocking {
        val permitted = AtomicBoolean(true)
        Fixture(activityAllowed = permitted::get).use { fixture ->
            val answer = CompletableDeferred<Reply<LiveConnection>>()
            fixture.transport.liveAnswer = answer
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            until { fixture.transport.opening.get() == 1 }
            permitted.set(false)
            val before = fixture.engine.snapshot()
            answer.complete(Reply.Answer(fixture.transport.socket))
            pull.answer.complete(Reply.Unreachable)
            withTimeout(2_000) { fixture.transport.socket.closed.await() }
            assertEquals(before, fixture.engine.snapshot())
            assertTrue(fixture.transport.socket.sends.isEmpty())
            assertEquals(1, fixture.transport.opening.get())
        }
    }

    @Test fun aDelayedLiveFrameCannotMutateTheHeldAccount() = runBlocking {
        val permitted = AtomicBoolean(true)
        Fixture(activityAllowed = permitted::get).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { socket.sends.any { it["op"] == Json.of("sub") } }
            permitted.set(false)
            val before = fixture.engine.snapshot()
            socket.frames.send(Json.objectOf("op" to Json.of("change"), "scope" to Json.of(product.text),
                "as" to Json.of("different-account"), "epoch" to Json.of("ep-1"), "seq" to Json.of(1)))
            pull.answer.complete(Reply.Unreachable)
            withTimeout(2_000) { socket.closed.await() }
            assertEquals(before, fixture.engine.snapshot())
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
        }
    }

    @Test fun deliveryUsesTheRegistryMinimumRatherThanItsAdditiveVersion() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(7), "minVersion" to Json.of(4)))
        Fixture(registry = client).use { fixture ->
            fixture.transport.schema = 7
            fixture.create()
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push()
            assertEquals("token:A", fixture.transport.hellos.receive())
            push.answer.complete(ok(push.request))
            assertTrue(sending.await())
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
            assertFalse(fixture.runtime.upgradeRequired)
        }
    }

    @Test fun theFirstPullLandingDuringTheSendersHelloDoesNotStrandTheQueuedPush() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            val hello = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = hello
            fixture.create()
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            pull.answer.complete(Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to Json.of("A"), "pages" to Json.array()))))
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") }
            hello.complete(helloResponse())
            assertEquals("the epoch learned during the hello asks for another hello before numbering",
                "token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            until { fixture.engine.device.current().entries().map { it.state } == listOf("acked") }
        }
    }

    @Test fun theFirstPullLandingDuringTheLeavingHelloStillSendsThePushLeavingOwes() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            val foregroundHello = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = foregroundHello
            fixture.create()
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            val leavingHello = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = leavingHello
            val leaving = async(start = CoroutineStart.UNDISPATCHED) { fixture.runtime.leave() }
            foregroundHello.complete(helloResponse())
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            pull.answer.complete(Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to Json.of("A"), "pages" to Json.array()))))
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") }
            fixture.transport.helloAnswer = null
            leavingHello.complete(helloResponse())
            assertEquals("the epoch learned during the hello asks for another hello before numbering",
                "token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            leaving.await()
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
        }
    }

    // A Redo of a held put asked on a replica that holds no epoch waits, so the sender rests with nothing numbered; once the first pull
    // gives the replica an epoch, the sender binds the Redo and sends it.
    @Test fun aRedoOnAReplicaWithNoEpochRestsTheSenderUntilTheFirstPullGivesItOne() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pull = fixture.pull()
            val day = RecordID("2026-11-24")
            val score = Json.objectOf("scope" to product.json, "t" to Json.of("day"), "id" to Json.of("2026-11-24"),
                "slot" to Json.objectOf("kind" to Json.of("field"), "name" to Json.of("score")))
            val undo = listOf(UndoSegment(0, listOf(UndoRecipe.read(Json.objectOf("kind" to Json.of("fields"), "restoreCommand" to Json.of("probe.restore"),
                "targets" to Json.array(Json.objectOf("target" to score, "defaultValue" to Json.of(0))))))))
            val act = fixture.engine.commitAct({ ActRequest(listOf(product), hold = true, undo = undo) to listOf(Gesture(listOf(Change.put("day", day, true, mapOf("score" to Json.of(5)))))) },
                { values, index, _ -> values[index] }).first as ActCommitOutcome.Committed
            val cancelled = fixture.engine.requestInverse(act.receipt.gestureId) as InverseResult.Cancelled
            assertTrue((fixture.engine.requestInverse(cancelled.inverseActId) as InverseResult.Pending).localChanged)
            assertFalse("the Redo's slot waits for an epoch, so nothing is numbered", fixture.runtime.senderStep())
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            pull.answer.complete(Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to Json.of("A"), "pages" to Json.array()))))
            val push = fixture.push()
            assertEquals(listOf(Json.of("probe.restore")), push.request.member("intents").arr().map { it.member("cmd").member("name") })
        }
    }

    @Test fun aLocalEpochChangeDuringHelloRequiresAnotherHelloBeforeNumbering() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val before = fixture.engine.device.current().entries().map { it.json }
            val next = fixture.engine.device.current().meta["nextN"]
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.engine.write(EngineOperation.hello) { it.meta = it.meta.with("serverEpoch" to Json.of("ep-2")) }
            answer.complete(helloResponse())
            assertTrue(sending.await())
            assertEquals(before, fixture.engine.device.current().entries().map { it.json })
            assertEquals(next, fixture.engine.device.current().meta["nextN"])
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fixture.transport.helloAnswer = null
            val retry = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push()
            val response = ok(push.request).value
            push.answer.complete(Reply.Answer(response.copy(body = response.body!!.with("epoch" to Json.of("ep-2")))))
            assertTrue(retry.await())
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
        }
    }

    @Test fun aNetworkChangeDuringHelloCannotNumberWorkEvenAfterReconnect() = runBlocking {
        for (reconnect in listOf(false, true)) Fixture().use { fixture ->
            fixture.create()
            val before = fixture.engine.device.current().entries().map { it.json }
            val next = fixture.engine.device.current().meta["nextN"]
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.runtime.connectivity(false)
            if (reconnect) fixture.runtime.connectivity(true)
            answer.complete(helloResponse())
            assertFalse(sending.await())
            assertEquals(before, fixture.engine.device.current().entries().map { it.json })
            assertEquals(next, fixture.engine.device.current().meta["nextN"])
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fixture.transport.helloAnswer = null
            if (!reconnect) fixture.runtime.connectivity(true)
            val retry = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            assertTrue(retry.await())
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
        }
    }

    @Test fun leavingDuringHelloRequiresFreshReadinessForTheIntentionalBackgroundFlush() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.enter()
            fixture.transport.helloAnswer = CompletableDeferred()
            fixture.create()
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            val before = fixture.engine.device.current().entries().map { it.json }
            val next = fixture.engine.device.current().meta["nextN"]
            val earlier = fixture.transport.helloAnswer!!
            val fresh = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = fresh
            val leaving = async(start = CoroutineStart.UNDISPATCHED) { fixture.runtime.leave() }
            // leave changes the lifecycle before waiting for the current sender turn.
            earlier.complete(helloResponse())
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            assertEquals(before, fixture.engine.device.current().entries().map { it.json })
            assertEquals(next, fixture.engine.device.current().meta["nextN"])
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fresh.complete(helloResponse())
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            leaving.await()
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
        }
    }

    @Test fun senderOnlyRecoveryRetainsAChangedServerEpochUntilTheExistingConflictReplaysWork() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val initial = async { fixture.runtime.senderStep(leaving = true) }
            val first = fixture.push(); first.answer.complete(ok(first.request)); assertTrue(initial.await())
            fixture.engine.commit(product, Gesture(listOf(Change.update("card", RecordID("card0001"), mapOf("title" to Json.of("Updated"))))))
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            val second = fixture.push()
            second.answer.complete(Reply.Answer(SyncResponse(409, Json.objectOf("serverTime" to Json.of(5_000),
                "epoch" to Json.of("ep-2"), "as" to Json.of("A"), "error" to Json.of("gap")))))
            assertTrue(sending.await())
            assertEquals(Json.of("ep-2"), fixture.engine.device.current().meta["serverEpoch"])
            assertEquals(listOf("ready", "ready"), fixture.engine.device.current().entries().map { it.state })
            val retry = async { fixture.runtime.senderStep(leaving = true) }
            val replay = fixture.push()
            val response = ok(replay.request).value
            replay.answer.complete(Reply.Answer(response.copy(body = response.body!!.with("epoch" to Json.of("ep-2")))))
            assertTrue(retry.await())
            assertEquals(listOf("acked", "acked"), fixture.engine.device.current().entries().map { it.state })
        }
    }

    @Test fun anOlderServerKeepsExactReadyWorkUntilAFreshCompatibleHelloDeliversItOnce() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(10), "minVersion" to Json.of(10)))
        Fixture(registry = client).use { fixture ->
            fixture.transport.schema = 8
            fixture.create()
            val work = fixture.engine.device.current().entries().single().json
            val next = fixture.engine.device.current().meta.member("nextN")
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals("token:A", fixture.transport.hellos.receive())
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            assertEquals(next, fixture.engine.device.current().meta.member("nextN"))
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertFalse(fixture.runtime.upgradeRequired)
            assertEquals(8L, fixture.engine.read(product) { it.serverSchema() })
            repeat(20) { assertFalse(fixture.runtime.senderStep(leaving = true)) }
            fixture.runtime.leave()
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            fixture.transport.schema = 10
            fixture.clock.wall += Constants.BACKOFF_BASE_MS
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push()
            assertEquals("token:A", fixture.transport.hellos.receive())
            push.answer.complete(ok(push.request))
            assertTrue(sending.await())
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(emptyList<EngineEvent>(), fixture.events.filter { it.outcome != EngineOutcome.success })
        }
    }

    @Test fun unknownAndCachedServerSchemaNeverAuthorizeDeliveryAndCancellationKeepsTheRetryFloor() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(8), "minVersion" to Json.of(8)))
        Fixture(registry = client).use { fixture ->
            fixture.create()
            fixture.engine.write(EngineOperation.hello) { it.meta = it.meta.with("serverSchema" to Json.of(8)) }
            val work = fixture.engine.device.current().entries().single().json
            fixture.transport.helloAnswer = CompletableDeferred(Reply.Unreachable)
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals("token:A", fixture.transport.hellos.receive())
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            fixture.clock.wall += Constants.BACKOFF_BASE_MS
            fixture.transport.helloAnswer = CompletableDeferred()
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            sending.cancelAndJoin()
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            assertFalse(fixture.runtime.upgradeRequired)
        }
    }

    @Test fun idleAndHeldOrDependentWorkDoNotNegotiateDelivery() = runBlocking {
        Fixture().use { fixture ->
            assertFalse(fixture.runtime.senderStep(leaving = true))
            fixture.create(held = true)
            fixture.engine.commit(product, Gesture(listOf(Change.update("card", RecordID("card0001"), mapOf("title" to Json.of("Later"))))))
            assertEquals(listOf("held", "ready"), fixture.engine.device.current().entries().map { it.state })
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
        }
    }

    @Test fun aHelloFromThePreviousAccountCannotNumberTheNewAccountsWork() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(8), "minVersion" to Json.of(8)))
        Fixture(registry = client).use { fixture ->
            fixture.create()
            val oldWork = fixture.engine.device.current().entries().single().json
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.engine.signOut("keep")
            fixture.engine.signIn("B", mapOf("probe" to false))
            fixture.tokens.save("B", "token:B")
            fixture.create()
            val newWork = fixture.engine.device.current().entries().single().json
            answer.complete(helloResponse(schema = 8))
            assertFalse(sending.await())
            assertEquals(newWork, fixture.engine.device.current().entries().single().json)
            assertEquals(oldWork, fixture.engine.device.replicas.single { it.account == "A" }.entries().single().json)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertFalse(fixture.runtime.upgradeRequired)
        }
    }

    @Test fun commitAndForegroundWakeupsKeepTheHelloFloorWhileReadsContinue() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(8), "minVersion" to Json.of(8)))
        Fixture(registry = client).use { fixture ->
            fixture.transport.schema = 7
            fixture.create()
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals("token:A", fixture.transport.hellos.receive())
            fixture.engine.commit(product, Gesture(listOf(Change.update("card", RecordID("card0001"), mapOf("title" to Json.of("Later"))))))
            val work = fixture.engine.device.current().entries().map { it.json }
            fixture.engine.subscribe(product)
            fixture.runtime.enter()
            until { fixture.transport.pulling.get() > 0 }
            fixture.runtime.leave()
            assertEquals(work, fixture.engine.device.current().entries().map { it.json })
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertFalse(fixture.runtime.upgradeRequired)
        }
    }

    @Test fun aSuccessfulHelloWithANewerClientMinimumCannotNumberQueuedWork() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(8), "minVersion" to Json.of(8)))
        Fixture(registry = client).use { fixture ->
            fixture.create()
            val work = fixture.engine.device.current().entries().single().json
            val response = helloResponse(schema = 9).value
            fixture.transport.helloAnswer = CompletableDeferred(Reply.Answer(response.copy(
                body = response.body!!.with("minSchema" to Json.of(9)))))
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.runtime.upgradeRequired)
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals("token:A", fixture.transport.hellos.receive())
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
        }
    }

    @Test fun actualHttpHelloGatesTheExactQueuedIntentAndTheLowerBoundStillStopsSync() = runBlocking {
        val client = Registry(registry.json.with("version" to Json.of(8), "minVersion" to Json.of(8)))
        val advertised = AtomicInteger(7)
        val replies = CopyOnWriteArrayList<Pair<String, String?>>()
        val pushes = CopyOnWriteArrayList<Json>()
        MockWebServer().use { server ->
            server.dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    replies.add(request.path!! to request.getHeader("Sync-Schema"))
                    val response = if (request.path == "/v1/sync/hello") {
                        if (advertised.get() == 9) upgradeRequired
                        else helloResponse(schema = advertised.get().toLong()).value
                    } else {
                        val body = Json.parse(request.body.readByteArray())
                        pushes.add(body)
                        ok(body).value
                    }
                    return MockResponse().setResponseCode(response.status).setHeader("Content-Type", "application/json")
                        .setBody(response.body!!.jcs)
                }
            }
            server.start()
            Fixture(registry = client).use { fixture ->
                fixture.runtime.shutdown()
                fixture.create()
                val original = fixture.engine.device.current().entries().single().json
                HTTPTransport(server.url("/").toString(), 8, EngineTelemetry { fixture.events.add(it) }).use { transport ->
                    SyncRuntime(fixture.engine, transport, fixture.tokens, "1", products = listOf("probe")).use { runtime ->
                        assertFalse(runtime.senderStep(leaving = true))
                        assertEquals(original, fixture.engine.device.current().entries().single().json)
                        assertEquals(emptyList<Json>(), pushes)
                        assertFalse(runtime.upgradeRequired)
                        advertised.set(8)
                        fixture.clock.wall += Constants.BACKOFF_BASE_MS
                        assertTrue(runtime.senderStep(leaving = true))
                        assertEquals(listOf("acked"), fixture.engine.device.current().entries().map { it.state })
                        assertEquals(1, pushes.size)
                        assertEquals(original.member("intent").with("n" to Json.of(1)), pushes.single().member("intents").arr().single())
                        assertFalse(runtime.senderStep(leaving = true))
                        fixture.engine.commit(product, Gesture(listOf(Change.update("card", RecordID("card0001"), mapOf("title" to Json.of("Later"))))))
                        val pending = fixture.engine.device.current().entries().last().json
                        advertised.set(9)
                        assertFalse(runtime.senderStep(leaving = true))
                        assertTrue(runtime.upgradeRequired)
                        assertEquals(pending, fixture.engine.device.current().entries().last().json)
                        assertEquals(1, pushes.size)
                        assertEquals(listOf("/v1/sync/hello" to "8", "/v1/sync/hello" to "8", "/v1/sync/push" to "8", "/v1/sync/hello" to "8"), replies)
                    }
                }
                fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
                until { fixture.events.any { it.operation == EngineOperation.shutdown } }
                assertEquals(emptyList<EngineEvent>(), fixture.events.filter { it.outcome == EngineOutcome.failure || it.outcome == EngineOutcome.timeout })
            }
        }
    }

    @Test fun signInAndReconnectPublishTheAdvertisedSchemaWithoutBlockingBoundOfflineRestoration() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.transport.schema = 6
            assertTrue(fixture.runtime.signIn("A", "token:A").isComplete)
            assertEquals(6L, fixture.engine.read(product) { it.serverSchema() })
        }
        Fixture(bound = false).use { fixture ->
            fixture.create(); fixture.transport.holdsRecords = true; fixture.transport.schema = 6
            val session = fixture.runtime.signIn("A", "token:A")
            assertFalse(session.isComplete)
            assertNull(fixture.engine.read(product) { it.serverSchema() })
            session.complete(mapOf("probe" to LineageAnswer.add))
            assertEquals(6L, fixture.engine.read(product) { it.serverSchema() })
        }
        Fixture().use { fixture ->
            fixture.transport.helloAnswer = CompletableDeferred()
            assertTrue(withTimeout(2_000) { fixture.runtime.signIn("A", "token:A") }.isComplete)
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            assertNull(fixture.engine.read(product) { it.serverSchema() })
            fixture.transport.helloAnswer!!.complete(Reply.Answer(SyncResponse(200, Json.objectOf(
                "as" to Json.of("A"), "schema" to Json.of(6), "minSchema" to Json.of(2)))))
            until { fixture.engine.read(product) { it.serverSchema() } == 6L }
            fixture.transport.helloAnswer = null; fixture.transport.schema = 5
            fixture.runtime.connectivity(false); fixture.runtime.connectivity(true)
            until { fixture.engine.read(product) { it.serverSchema() } == 5L }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.runtime.connectivity(true)
            yield()
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            for ((status, account) in listOf(401 to "A", 200 to "B")) {
                fixture.transport.helloAnswer = CompletableDeferred(Reply.Answer(SyncResponse(status,
                    Json.objectOf("as" to Json.of(account), "schema" to Json.of(99), "minSchema" to Json.of(2)))))
                fixture.runtime.hello("token:A")
                assertNull(fixture.engine.read(product) { it.serverSchema() })
                fixture.transport.helloAnswer = null; fixture.transport.schema = 6
                fixture.engine.reauthenticate(); fixture.runtime.hello("token:A")
                assertEquals(6L, fixture.engine.read(product) { it.serverSchema() })
            }
        }
    }

    @Test fun reauthenticationRefreshesSchemaAndFailedNegotiationCanRetryAfterRestart() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.schema = 6
            // Isolate the failing hello from the runtime's initial storage sweep.
            val workers = (SyncRuntime::class.java.getDeclaredField("scope").also { it.isAccessible = true }
                .get(fixture.runtime) as CoroutineScope).coroutineContext[Job]!!.children.toList()
            workers.forEach { it.cancelAndJoin() }
            val before = fixture.engine.snapshot()
            fixture.engine.failNextCommit()
            val failure = runCatching { fixture.runtime.hello("token:A") }.exceptionOrNull()
            assertTrue(failure is CommitFailure)
            assertEquals(CommitFailure.Kind.storeFailure, (failure as CommitFailure).kind)
            assertNull(fixture.engine.read(product) { it.serverSchema() })
            val snapshot = fixture.engine.snapshot()
            assertEquals(before, snapshot)
            Fixture(snapshot = snapshot).use { restarted ->
                restarted.transport.helloAnswer = CompletableDeferred()
                restarted.runtime.reauthenticate("token:A")
                assertEquals("token:A", withTimeout(2_000) { restarted.transport.hellos.receive() })
                assertNull(restarted.engine.read(product) { it.serverSchema() })
                restarted.transport.helloAnswer!!.complete(helloResponse())
                until { restarted.engine.read(product) { it.serverSchema() } == 6L }
                restarted.transport.helloAnswer = CompletableDeferred(helloResponse(schema = 5))
                restarted.runtime.reauthenticate("token:A-new")
                until { restarted.engine.read(product) { it.serverSchema() } == 5L }
            }
        }
    }

    @Test fun closingAnEngineWhileItsRuntimeCallbackIsRunningCancelsOwnedWorkersWithoutLeakingFailures() = runBlocking {
        for (closeRuntime in listOf(true, false)) Fixture().use { fixture ->
            val owner = (SyncRuntime::class.java.getDeclaredField("scope").also { it.isAccessible = true }
                .get(fixture.runtime) as CoroutineScope).coroutineContext[Job]!!
            val workers = owner.children.toList()
            val completions = workers.map { worker -> CompletableDeferred<Throwable?>().also { ended ->
                worker.invokeOnCompletion { ended.complete(it) }
            } }
            // The change collector hears the subscription and waits, inside its callback, for the engine's lock this thread holds while the engine closes.
            fixture.engine.lock.lock()
            try {
                fixture.engine.subscribe(product)
                until { Thread.getAllStackTraces().keys.any { it.name.contains("@sync#") && fixture.engine.lock.hasQueuedThread(it) } }
                if (closeRuntime) fixture.runtime.close()
                fixture.engine.close()
            } finally { fixture.engine.lock.unlock() }
            withTimeout(2_000) { workers.joinAll() }
            assertTrue(owner.isCancelled)
            assertTrue(completions.map { it.await() }.all { it == null || it is CancellationException })
            assertFalse(fixture.events.any { it.outcome == EngineOutcome.failure })
        }
    }

    @Test fun runtimeWorkerBoundariesReportUnexpectedFailuresAndPropagateCancellation() = runBlocking {
        for (cancelled in listOf(false, true)) Fixture().use { fixture ->
            val owner = (SyncRuntime::class.java.getDeclaredField("scope").also { it.isAccessible = true }
                .get(fixture.runtime) as CoroutineScope).coroutineContext[Job]!!
            val workers = owner.children.toSet()
            val entered = CompletableDeferred<Unit>()
            val release = java.util.concurrent.CountDownLatch(1)
            val once = AtomicBoolean(true)
            // The hello a re-authentication starts runs on a worker of its own and reads the clock as it sends.
            fixture.clock.beforeReading = {
                if (Thread.currentThread().name.contains("@hello#") && once.compareAndSet(true, false)) {
                    entered.complete(Unit)
                    release.await(2, java.util.concurrent.TimeUnit.SECONDS)
                    if (cancelled) throw CancellationException("cancelled")
                    throw java.io.IOException("secret-token/private-content")
                }
            }
            fixture.runtime.reauthenticate("token:A")
            withTimeout(2_000) { entered.await() }
            val completion = CompletableDeferred<Throwable?>()
            owner.children.single { it !in workers }.invokeOnCompletion { completion.complete(it) }
            release.countDown()
            val failure = withTimeout(2_000) { completion.await() }
            if (cancelled) assertTrue(failure is CancellationException) else assertNull(failure)
            fixture.engine.report(EngineOperation.hello, EngineOutcome.refused)
            until { fixture.events.any { it.operation == EngineOperation.hello && it.outcome == EngineOutcome.refused } }
            assertEquals(if (cancelled) emptyList() else listOf(EngineEvent(EngineOperation.hello, EngineOutcome.failure)),
                fixture.events.filter { it.outcome == EngineOutcome.failure })
            assertTrue(owner.isActive)
        }
    }

    private class ReleaseSleeper : EngineSleeper {
        class Sleep(val ms: Long) { val resume = CompletableDeferred<Unit>(); val ended = CompletableDeferred<Unit>() }
        val sleeps = CopyOnWriteArrayList<Sleep>()
        val failedWriter = AtomicReference<Thread?>()
        val retries = Channel<Sleep>(Channel.UNLIMITED)
        override suspend fun sleep(ms: Long) {
            val sleep = Sleep(ms); sleeps.add(sleep)
            if (failedWriter.compareAndSet(Thread.currentThread(), null)) retries.trySend(sleep)
            try { sleep.resume.await() } finally { sleep.ended.complete(Unit) }
        }
    }
    private inner class FailedReleaseFixture(failures: Int) : AutoCloseable {
        val clock = Clock()
        val sleeper = ReleaseSleeper()
        val transport = Transport()
        val attempts = AtomicInteger()
        val initial = Engine.memory(registry, clock = clock, identities = Identities(), actor = "r_aaaaaaaaaaaa").use { seed ->
            seed.signIn("A", mapOf("probe" to false))
            seed.commit(product, Gesture(listOf(Change.create("card", NewID.Given(RecordID("card0001")))), hold = true))
            clock.wall = seed.undoOffers().single().releaseAt
            seed.snapshot()
        }
        private val delegate = MemoryStore(registry, initial)
        private val store = object : EngineStore by delegate {
            override fun <T> transaction(body: () -> T): T = delegate.transaction {
                fun held() = DeviceState(delegate.metadata()).current().entries().any { it.state == "held" }
                val wasHeld = held()
                body().also {
                    if (wasHeld && !held() && attempts.incrementAndGet() <= failures) {
                        sleeper.failedWriter.set(Thread.currentThread()); throw StoreFailure()
                    }
                }
            }
        }
        val engine = Engine(registry, store, clock, Identities { it - 1 }, "r_aaaaaaaaaaaa")
        val runtime = SyncRuntime(engine, transport, Tokens().also { it.save("A", "token:A") }, "1", sleeper, listOf("probe"))
        override fun close() { runtime.close(); engine.close() }
    }

    // A release the store fails goes again on the backoff ladder, never sooner than a second.
    @Test fun releaseTimerRetriesStorageFailuresOnTheBackoffLadderAndEventuallySendsTheHeldGesture() = runBlocking {
        FailedReleaseFixture(failures = 3).use { fixture ->
            val retries = mutableListOf<Long>()
            repeat(3) { index ->
                until { fixture.attempts.get() == index + 1 }
                val retry = withTimeout(2_000) { fixture.sleeper.retries.receive() }
                retries.add(retry.ms)
                assertEquals("held", fixture.engine.snapshot().let { snapshot -> snapshot.member("replicas").arr().single { it.member("meta").member("replica") == snapshot.member("active") } }.member("outbox").arr().single().member("state").str())
                retry.resume.complete(Unit)
            }
            assertEquals(listOf(1_000L, 1_999, 3_999), retries)
            until { fixture.attempts.get() == 4 }
            fixture.runtime.enter()
            val push = withTimeout(2_000) { fixture.transport.pushes.receive() }
            assertEquals(1, push.request.member("intents").arr().size)
            push.answer.complete(ok(push.request))
            until { fixture.engine.snapshot().let { snapshot -> snapshot.member("replicas").arr().single { it.member("meta").member("replica") == snapshot.member("active") } }.member("outbox").arr().single().member("state") == Json.of("acked") }
            assertEquals(4, fixture.attempts.get())
            assertTrue(fixture.engine.undoOffers().isEmpty())
        }
    }

    @Test fun shutdownCancelsReleaseBackoffWithoutRetryingOrPublishingTheFailedRelease() = runBlocking {
        FailedReleaseFixture(failures = 3).use { fixture ->
            until { fixture.attempts.get() == 1 }
            val retry = withTimeout(2_000) { fixture.sleeper.retries.receive() }
            assertEquals(Constants.BACKOFF_BASE_MS, retry.ms)
            fixture.runtime.close()
            withTimeout(2_000) { while (fixture.sleeper.sleeps.any { !it.ended.isCompleted }) delay(1) }
            retry.resume.complete(Unit)
            assertEquals(1, fixture.attempts.get())
            assertEquals("held", fixture.engine.snapshot().let { snapshot -> snapshot.member("replicas").arr().single { it.member("meta").member("replica") == snapshot.member("active") } }.member("outbox").arr().single().member("state").str())
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
        }
    }

    @Test fun concurrentSenderTurnsRetryExactlyTheSameNumberedBatchAfterALostReply() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val first = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            val second = async { fixture.runtime.senderStep(leaving = true) }
            delay(30)
            assertEquals(1, fixture.transport.activePushes.get())
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            request.answer.complete(Reply.Unreachable)
            assertTrue(first.await())
            val retry = fixture.push()
            assertEquals(request.request, retry.request)
            assertEquals("token:A", retry.token)
            retry.answer.complete(ok(retry.request))
            assertTrue(second.await())
            assertEquals(1, fixture.transport.maximumPushes.get())
            assertEquals("acked", fixture.engine.device.current().entries().single().state)
        }
    }

    @Test fun unreachableReplyKeepsSentIntentDigestNumberAndLineage() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val send = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            val numbered = fixture.engine.device.current().entries().single().json
            request.answer.complete(Reply.Unreachable); assertTrue(send.await())
            assertEquals(numbered, fixture.engine.device.current().entries().single().json)
            assertEquals("sent", numbered.member("state").str())
            assertEquals("A", numbered.member("lineage").str())
            assertEquals(0L, fixture.engine.device.current().meta.member("ackThrough").long())
        }
    }

    @Test fun sameAccountSignInReauthenticatesAndPreservesItsReplicaAndHeldWork() = runBlocking {
        Fixture().use { fixture ->
            fixture.create(held = true)
            fixture.engine.write(EngineOperation.lifecycle) { it.meta = it.meta.with("authPaused" to Json.of(true)) }
            fixture.transport.helloAnswer = CompletableDeferred(helloResponse())
            val replica = fixture.engine.activeReplica()
            val work = fixture.engine.device.current().entries().single().json
            assertTrue(fixture.runtime.signIn("A", "token:A-new").isComplete)
            assertEquals(replica, fixture.engine.activeReplica())
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            assertEquals("held", fixture.engine.device.current().entries().single().state)
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals("token:A-new", fixture.tokens.token("A"))
            assertEquals("token:A-new", withTimeout(2_000) { fixture.transport.hellos.receive() })
            until { fixture.engine.read(product) { it.serverSchema() } == 6L }
        }
    }

    @Test fun missingTokenPausesWithoutNumberingOrSending() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val work = fixture.engine.device.current().entries().single().json
            fixture.tokens.values.remove("A")
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
        }
    }

    @Test fun helloMadeUnderOldTokenCannotPauseAReauthenticatedSeat() = runBlocking {
        Fixture().use { fixture ->
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val hello = async { fixture.runtime.hello("token:A") }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.transport.helloAnswer = CompletableDeferred(helloResponse(schema = 5))
            fixture.runtime.reauthenticate("token:A-new")
            until { fixture.engine.read(product) { it.serverSchema() } == 5L }
            answer.complete(Reply.Answer(SyncResponse(401)))
            hello.await()
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals("token:A-new", fixture.tokens.token("A"))
            assertEquals(5L, fixture.engine.read(product) { it.serverSchema() })
        }
    }

    // §7.4 What holds work back: a push the account's newer token did not make leaves no failure behind, so its 401 holds
    // nothing back; a 5xx the server answers holds its scopes back as unavailable.
    @Test fun aPushRefusedUnderAnOldTokenRecordsNoFailureAndA5xxIsUnavailable() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val stale = async { fixture.runtime.senderStep(leaving = true) }
            val refused = fixture.push()
            fixture.tokens.save("A", "token:A-new")
            refused.answer.complete(Reply.Answer(SyncResponse(401)))
            assertFalse(stale.await())
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals(emptyMap<String, Map<ScopeRef, PushFailure>>(), fixture.engine.pushFailures)
            fixture.transport.helloAnswer = CompletableDeferred(helloResponse())
            val failing = async { fixture.runtime.senderStep(leaving = true) }
            val unavailable = fixture.push()
            assertEquals("token:A-new", unavailable.token)
            unavailable.answer.complete(Reply.Answer(SyncResponse(502)))
            failing.await()
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.unavailable)), fixture.engine.pushFailures)
            settles(setOf(product)) { fixture.engine.status.state.value.unavailablePushes }
        }
    }

    // §7.4: the server holds the write, so an ok whose receipt the replica cannot read still acknowledges its entry. Its projections end at
    // once, sync goes on, and the malformed push is reported without its content.
    @Test fun anOkWithoutTheReceiptItsOptedCommandNeedsAcknowledgesItsEntryAndReportsTheMalformedPush() = runBlocking {
        Fixture().use { fixture ->
            fixture.engine.commit(product, Gesture(emptyList(), command = Command("probe.capture", Json.objectOf())))
            val step = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push()
            push.answer.complete(ok(push.request))
            assertTrue(step.await())
            assertEquals(emptyList<Entry>(), fixture.engine.device.current().entries())
            settles(true) { EngineEvent(EngineOperation.sync, EngineOutcome.failure, "sync-push-malformed") in fixture.events }
            assertEquals(emptyMap<String, Map<ScopeRef, PushFailure>>(), fixture.engine.pushFailures)
        }
    }

    @Test fun pushServedAsAnotherAccountPausesWithoutApplyingItsResults() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val send = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            val numbered = fixture.engine.device.current().entries().single().json
            request.answer.complete(ok(request.request, "B")); assertTrue(send.await())
            assertTrue(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals(numbered, fixture.engine.device.current().entries().single().json)
            assertEquals(0L, fixture.engine.device.current().meta.member("ackThrough").long())
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
        }
    }

    @Test fun latePushReplyAfterSignOutUpdatesOnlyTheSendingDormantReplica() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val send = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            assertTrue(fixture.engine.signOut("keep").member("complete").bool())
            fixture.tokens.save("B", "token:B"); fixture.engine.signIn("B", mapOf("probe" to false))
            val before = fixture.engine.device.current().json()
            request.answer.complete(ok(request.request)); send.await()
            assertEquals(before, fixture.engine.device.current().json())
            assertEquals("B", fixture.engine.device.current().account)
            val dormant = fixture.engine.device.replicas.single { it.account == "A" }
            assertEquals("dormant", dormant.state)
            assertEquals("acked", dormant.entries().single().state)
            assertEquals(1L, dormant.meta.member("ackThrough").long())
        }
    }

    @Test fun shutdownCancelsAHangingBackgroundPushAndKeepsItRetryable() = runBlocking {
        Fixture().use { fixture ->
            fixture.create(); fixture.runtime.enter()
            val request = fixture.push()
            fixture.runtime.shutdown(1_000)
            withTimeout(1_000) { request.cancelled.await() }
            assertEquals(0, fixture.transport.activePushes.get())
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertFalse(fixture.runtime.senderStep(leaving = true))
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertFalse(fixture.events.any { it.operation == EngineOperation.push && it.outcome == EngineOutcome.failure })
        }
    }

    @Test fun leaveClosesLiveAndPreventsFurtherPullsUntilForegroundReturns() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.enter()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { fixture.transport.pulling.get() > 0 }
            fixture.runtime.leave()
            withTimeout(1_000) { socket.closed.await() }
            val pulls = fixture.transport.pulling.get()
            assertFalse(fixture.runtime.pullerStep())
            delay(50)
            assertEquals(pulls, fixture.transport.pulling.get())
        }
    }

    @Test fun aPullStepAlreadyUnderWayWhenTheAppLeavesSendsNoRequest() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.enter()
            withTimeout(2_000) { fixture.transport.opened.await() }
            until { fixture.transport.pulling.get() > 0 }
            val inside = CompletableDeferred<Unit>()
            val release = java.util.concurrent.CountDownLatch(1)
            fixture.clock.beforeReading = {
                if (Thread.currentThread().name.startsWith("held-puller") && !inside.isCompleted) { inside.complete(Unit); release.await() }
            }
            @Suppress("UNCHECKED_CAST")
            (SyncRuntime::class.java.getDeclaredField("pullWanted").apply { isAccessible = true }.get(fixture.runtime) as MutableSet<ScopeRef>).add(product)
            newSingleThreadContext("held-puller").use { held ->
                val step = async(held) { fixture.runtime.pullerStep() }
                withTimeout(2_000) { inside.await() }
                val pulls = fixture.transport.pulling.get()
                fixture.runtime.leave()
                release.countDown()
                withTimeout(2_000) { step.await() }
                assertEquals("a step that passed its foreground check before the leave sends nothing after it",
                    pulls, fixture.transport.pulling.get())
            }
        }
    }

    @Test fun anonymousReplicaPullsItsExplicitReadableTreeWithoutCredentialsOrLive() = runBlocking {
        Fixture(bound = false).use { fixture ->
            val tree = ScopeRef.tree("b_00000001")
            fixture.transport.controlPulls = true
            fixture.engine.subscribe(tree); fixture.runtime.enter()
            val request = fixture.pull()
            assertNull(request.token)
            assertEquals(listOf(tree.text), request.request.member("scopes").arr().map { it.member("scope").str() })
            request.answer.complete(Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000),
                "epoch" to Json.of("ep-1"), "as" to Json.Null, "pages" to Json.array()))))
            assertEquals(0, fixture.transport.opening.get())
            assertFalse(fixture.runtime.senderStep(leaving = true))
        }
    }

    @Test fun boundReplicaPairsAnExplicitTreeWithItsOwnOverlay() = runBlocking {
        Fixture().use { fixture ->
            val tree = ScopeRef.tree("b_00000001")
            fixture.transport.controlPulls = true
            fixture.engine.subscribe(tree); fixture.runtime.enter()
            val request = fixture.pull()
            assertEquals(setOf(product.text, tree.text, "self/overlay/b_00000001"), request.request.member("scopes").arr().map { it.member("scope").str() }.toSet())
            request.answer.complete(Reply.Unreachable)
            Unit
        }
    }

    @Test fun unavailablePullWaitBlocksANewScopeUntilItsGlobalServerDeadline() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val first = fixture.pull()
            first.answer.complete(Reply.Failed(SyncResponse(503, Json.objectOf("retryAfterMs" to Json.of(10_000)))))
            delay(30)
            fixture.engine.subscribe(ScopeRef.tree("b_00000001"))
            val turn = async { fixture.runtime.pullerStep() }
            delay(30)
            val extra = fixture.transport.pulls.tryReceive()
            extra.getOrNull()?.answer?.complete(Reply.Unreachable)
            turn.await()
            assertTrue("503 asked every pull to wait, including a newly subscribed scope", extra.isFailure)
            assertEquals(1, fixture.transport.pulling.get())
            fixture.clock.wall += 10_000
            val due = async { fixture.runtime.pullerStep() }
            val next = fixture.pull()
            assertEquals(setOf(product.text, "tree/b_00000001", "self/overlay/b_00000001"), next.request.member("scopes").arr().map { it.member("scope").str() }.toSet())
            next.answer.complete(Reply.Unreachable); due.await(); Unit
        }
    }

    // The clock stands still and every backoff draws half its bound, so only an asked-for pull can come early. A pull
    // step waits for the one in flight, so each "nothing is due" is read after it.
    @Test fun pullAgainAsksAtOnceAfterAFailedPullButKeepsTheServersRetryAfter() = runBlocking {
        Fixture(draw = { it / 2 }).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Unreachable)
            assertFalse("a failed pull waits out its backoff", fixture.runtime.pullerStep())
            assertTrue(fixture.runtime.pullAgain())
            fixture.pull().answer.complete(Reply.Failed(SyncResponse(503, Json.objectOf("retryAfterMs" to Json.of(10_000)))))
            assertFalse(fixture.runtime.pullerStep())
            assertTrue(fixture.runtime.pullAgain())
            assertFalse("a server's retry-after outlasts the request", fixture.runtime.pullerStep())
            assertTrue(fixture.transport.pulls.tryReceive().isFailure)
            fixture.clock.wall += 10_000
            // The asked-for pull goes at the next step once the retry-after has passed: this one, or the worker's own if a wake still reaches it.
            val step = async { fixture.runtime.pullerStep() }
            assertEquals(listOf(product.text), fixture.pull().also { it.answer.complete(Reply.Unreachable) }
                .request.member("scopes").arr().map { it.member("scope").str() })
            step.await()
            assertFalse(fixture.runtime.pullerStep())
            assertEquals(3, fixture.transport.pulling.get())
            fixture.runtime.connectivity(false)
            assertFalse("offline, nothing can be asked for", fixture.runtime.pullAgain())
        }
    }

    // Each asked-for pull that fails steps the backoff on: the draws climb the ladder rather than restarting it.
    @Test fun pullAgainKeepsTheBackoffStepAcrossRepeatedFailures() = runBlocking {
        Fixture(draw = { it / 2 }).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Failed(SyncResponse(500, Json.objectOf())))
            assertFalse(fixture.runtime.pullerStep())
            repeat(2) {
                assertTrue(fixture.runtime.pullAgain())
                fixture.pull().answer.complete(Reply.Failed(SyncResponse(500, Json.objectOf())))
                assertFalse(fixture.runtime.pullerStep())
            }
            assertEquals("the backoff draws", listOf(1_000, 2_000, 4_000), fixture.identities.bounds.filter { it >= 1_000 })
        }
    }

    // A pull answered with every scope's page complete, or with `more` on each: rows-free pages from the epoch's start.
    private fun pages(request: Json, more: Boolean) = Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000),
        "epoch" to Json.of("ep-1"), "as" to Json.of("A"), "pages" to Json.Arr(request.member("scopes").arr().map { asked ->
            Json.objectOf("scope" to asked.member("scope"), "kind" to Json.of("rows"), "rows" to Json.array(),
                "cursor" to Json.of(WireCursor("ep-1", "live", 0).text), "more" to Json.of(more), "seq" to Json.of(0),
                "digest" to Json.of(ScopeDigest.ZERO.hex))
        }))))

    // Every pull sent is numbered and ends once: an unanswered or refused one fails, a page with more to read lands without
    // catching up, and the pull that reads the rest lands caught up under its own number.
    @Test fun pullsNumberEachPullAndSayHowTheLatestEnded() = runBlocking {
        Fixture(draw = { it / 2 }).use { fixture ->
            fixture.transport.controlPulls = true
            val replica = fixture.engine.activeReplica()
            fun pulls() = fixture.runtime.pulls.value.copy(blocked = false)
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Unreachable)
            until { pulls().ended == 1L }
            assertEquals(Pulls(replica, sent = 1, ended = 1, caughtUp = 0, failed = true), pulls())
            assertTrue(fixture.runtime.pullAgain())
            val paged = fixture.pull()
            assertEquals("a pull in flight is sent, not ended", Pulls(replica, sent = 2, ended = 1, failed = true), pulls())
            paged.answer.complete(pages(paged.request, more = true))
            until { pulls().ended == 2L }
            val step = async { fixture.runtime.pullerStep() }
            val rest = fixture.pull()
            assertEquals("a page with more lands without catching up", Pulls(replica, sent = 3, ended = 2, caughtUp = 0), pulls())
            rest.answer.complete(pages(rest.request, more = false))
            step.await()
            assertEquals(Pulls(replica, sent = 3, ended = 3, caughtUp = 3), pulls())
        }
    }

    // No pull can be attempted off the network or without a token, and the pulls say so beside their count.
    @Test fun pullsSayWhenNoPullCanBeAttempted() = runBlocking {
        Fixture(draw = { it / 2 }).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Unreachable)
            until { fixture.runtime.pulls.value.ended == 1L }
            assertFalse(fixture.runtime.pulls.value.blocked)
            fixture.runtime.connectivity(false)
            until { fixture.runtime.pulls.value.blocked }
            assertFalse(fixture.runtime.pullAgain())
            fixture.runtime.connectivity(true)
            until { !fixture.runtime.pulls.value.blocked }
            fixture.tokens.delete("A")
            fixture.runtime.enter()
            until { fixture.runtime.pulls.value.blocked }
        }
    }

    // §7.5 step 4: a scope whose digest checks stopped is pulled as any other, so a phone with nothing to push whose every
    // scope stopped still hears the server's 426 on its next foreground, and the status says so with nothing written.
    @Test fun aDigestStoppedScopeIsStillPulledAndHearsTheServersUpgrade() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            var answer: Reply<SyncResponse> = Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to Json.of("A"), "pages" to Json.array(Json.objectOf("scope" to Json.of(product.text), "kind" to Json.of("rows"),
                    "rows" to Json.array(), "cursor" to Json.of(WireCursor("ep-1", "live", 1).text), "more" to Json.of(false),
                    "seq" to Json.of(1), "digest" to Json.of("1".padStart(64, '0')))))))
            // The runtime may start the next pull on its own, and a receive cancelled mid-handover loses its pull, so one answerer stays for the whole test.
            val answering = launch { for (pull in fixture.transport.pulls) pull.answer.complete(answer) }
            fixture.runtime.enter()
            until { fixture.runtime.pulls.value.ended >= 1 }
            assertTrue(fixture.runtime.pullAgain())
            until { fixture.runtime.pulls.value.ended >= 2 }
            assertEquals(Json.of("1"), fixture.engine.device.current().cursors[product.text]?.get("digestStop"))
            fixture.runtime.leave()
            answer = Reply.Failed(upgradeRequired)
            fixture.runtime.enter()
            withTimeout(2_000) { fixture.engine.status.state.first { it.upgradeRequired } }
            answering.cancelAndJoin()
            assertTrue(fixture.transport.hellos.tryReceive().isFailure)
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertEquals(emptyList<Json>(), fixture.engine.device.current().entries().map { it.json })
        }
    }

    // §9.6: only a 200 hello's `minSchema` says this app is too old; another answer that carries one is no such verdict.
    @Test fun onlyASuccessfulHellosMinimumRequiresAnUpgrade() = runBlocking {
        Fixture().use { fixture ->
            for (status in listOf(401, 503)) {
                fixture.transport.helloAnswer = CompletableDeferred(Reply.Failed(SyncResponse(status, Json.objectOf("serverTime" to Json.of(5_000),
                    "epoch" to Json.of("ep-1"), "minSchema" to Json.of(99)))))
                fixture.runtime.hello("token:A")
                assertFalse("$status", fixture.runtime.upgradeRequired)
            }
            fixture.transport.helloAnswer = CompletableDeferred(Reply.Answer(helloResponse().value.let { it.copy(body = it.body!!.with("minSchema" to Json.of(99))) }))
            fixture.runtime.hello("token:A")
            assertTrue(fixture.runtime.upgradeRequired)
        }
    }

    // The arithmetic the readers rely on: a pull from another replica starts afresh, an end for a replica no longer
    // current changes nothing, and a reader who asked sees a failure only once a pull ends after the ask.
    @Test fun pullsStallOnlyWhenNothingMoreIsComing() {
        val one = Pulls("one").sending("one").ending("one", 1, landed = false, caughtUp = false)
        assertEquals(Pulls("one", sent = 1, ended = 1, failed = true), one)
        assertEquals(Pulls("two", sent = 1), one.sending("two"))
        assertEquals(one, one.ending("two", 2, landed = true, caughtUp = true))
        assertTrue(one.stalled(null))
        assertFalse("asked after it ended", one.stalled(one))
        assertTrue("asked on another replica", one.stalled(Pulls("two", ended = 5)))
        assertFalse("a pull in flight", one.sending("one").stalled(null))
        assertTrue("nothing can run", Pulls("one", blocked = true).stalled(Pulls("one")))
        assertEquals(1L, Pulls("one").sending("one").ending("one", 1, landed = true, caughtUp = true).caughtUp)
    }

    // With the account's token gone there is no seat to pull as, so nothing is asked and the tap says so.
    @Test fun pullAgainAsksNothingWithoutASeat() = runBlocking {
        Fixture(draw = { it / 2 }).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Unreachable)
            assertFalse(fixture.runtime.pullerStep())
            fixture.tokens.delete("A")
            assertFalse(fixture.runtime.pullAgain())
            assertFalse(fixture.runtime.pullerStep())
            assertEquals(1, fixture.transport.pulling.get())
        }
    }

    @Test fun lateLiveFrameAfterAccountChangeCannotPauseTheNewAccount() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.enter()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { socket.sends.any { it["op"] == Json.of("sub") } }
            assertTrue(fixture.engine.signOut("keep").member("complete").bool())
            fixture.tokens.save("B", "token:B"); fixture.engine.signIn("B", mapOf("probe" to false))
            socket.frames.trySend(Json.objectOf("op" to Json.of("change"), "scope" to Json.of(product.text), "as" to Json.of("A"),
                "epoch" to Json.of("ep-1"), "seq" to Json.of(1)))
            withTimeout(2_000) { socket.closed.await() }
            assertEquals("B", fixture.engine.device.current().account)
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
        }
    }

    @Test fun trafficWithoutPongCannotExtendTheOutstandingPingDeadlineAndTheLateSocketIsOneUnreachableTimeout() = runBlocking {
        val paused = CompletableDeferred<Unit>()
        Fixture(sleeper = object : EngineSleeper {
            override suspend fun sleep(ms: Long) { if (ms == 1L) paused.complete(Unit); awaitCancellation() }
        }).use { fixture ->
            fixture.transport.refuseReopen = true
            fixture.runtime.enter()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { socket.sends.any { it["op"] == Json.of("sub") } }
            fixture.clock.wall += Constants.LIVE_PING_MS
            until { socket.sends.any { it["op"] == Json.of("ping") } }
            fixture.clock.wall += 100
            socket.frames.send(Json.objectOf("op" to Json.of("unknown")))
            delay(30)
            fixture.clock.wall += Constants.LIVE_PONG_MS
            socket.frames.trySend(Json.objectOf("op" to Json.of("unknown")))
            withTimeout(2_000) { socket.closed.await() }
            withTimeout(2_000) { paused.await() }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(listOf(EngineEvent(EngineOperation.live, EngineOutcome.timeout, "unreachable")),
                fixture.events.filter { it.operation == EngineOperation.live })
        }
    }

    @Test fun signOutKeepsHttpTransportUsableAndAnInterruptedSignInResumesWithItsCredential() = runBlocking {
        for (loseResponse in listOf(false, true)) {
            val sever = AtomicBoolean(false)
            val drop = AtomicBoolean(false)
            val previous = AtomicReference<okhttp3.Connection>()
            val reused = AtomicBoolean(false)
            val client = okhttp3.OkHttpClient.Builder().eventListener(object : okhttp3.EventListener() {
                override fun connectionAcquired(call: okhttp3.Call, connection: okhttp3.Connection) {
                    if (sever.compareAndSet(true, false)) {
                        reused.set(previous.get() === connection)
                        connection.socket().close()
                    }
                    previous.set(connection)
                }
            }).build()
            MockWebServer().use { server ->
                server.dispatcher = object : Dispatcher() {
                    override fun dispatch(request: RecordedRequest): MockResponse {
                        if (request.path != "/v1/sync/hello") return MockResponse().setResponseCode(404)
                        val account = when (request.getHeader("Authorization")) {
                            "Bearer token-A" -> "A"
                            "Bearer token-B" -> "B"
                            else -> return MockResponse().setResponseCode(401)
                        }
                        if (drop.get()) return MockResponse().setSocketPolicy(okhttp3.mockwebserver.SocketPolicy.DISCONNECT_AFTER_REQUEST)
                        return MockResponse().setBody(Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("epoch"),
                            "schema" to Json.of(registry.version), "minSchema" to Json.of(registry.minVersion),
                            "holdsRecords" to Json.objectOf("probe" to Json.of(false)), "as" to Json.of(account)).jcs)
                    }
                }
                val tokens = Tokens()
                Engine.memory(registry, clock = Clock()).use { engine ->
                    HTTPTransport("http://127.0.0.1:${server.port}/", registry.version.toInt(), client = client).use { transport ->
                        SyncRuntime(engine, transport, tokens, "test", products = listOf("probe")).use { runtime ->
                            assertTrue(runtime.signIn("A", "token-A").isComplete)
                            val first = server.takeRequest(2, java.util.concurrent.TimeUnit.SECONDS)!!
                            assertEquals("GET", first.method)
                            assertEquals("Bearer token-A", first.getHeader("Authorization"))
                            assertTrue(runtime.signOut().finish(SignOutChoice.keep).member("complete").bool())
                            assertNull(tokens.token("A"))
                            sever.set(!loseResponse); drop.set(loseResponse)
                            if (loseResponse) {
                                val failure = runCatching { runtime.signIn("B", "token-B") }.exceptionOrNull()
                                assertEquals(EngineError.Code.unreachable, (failure as EngineError).code)
                                // The hello is lost on the reused socket, then on the fresh connection it tries once more.
                                repeat(2) {
                                    val interrupted = server.takeRequest(2, java.util.concurrent.TimeUnit.SECONDS)!!
                                    assertEquals("GET", interrupted.method)
                                    assertEquals("Bearer token-B", interrupted.getHeader("Authorization"))
                                }
                                assertEquals(3, server.requestCount)
                                assertEquals("token-B", tokens.token("B"))
                                drop.set(false)
                                assertTrue(requireNotNull(runtime.resumeSignIn()).isComplete)
                            } else {
                                assertTrue(runtime.signIn("B", "token-B").isComplete)
                                assertTrue(reused.get())
                            }
                            val second = server.takeRequest(2, java.util.concurrent.TimeUnit.SECONDS)!!
                            assertEquals("GET", second.method)
                            assertEquals("Bearer token-B", second.getHeader("Authorization"))
                            assertEquals(if (loseResponse) 4 else 2, server.requestCount)
                            assertEquals("B", engine.lock.withLock { engine.device.current().account })
                            assertNull(tokens.token("A"))
                            assertEquals("token-B", tokens.token("B"))
                        }
                    }
                }
            }
        }
    }

    // §9.5 on the wire: a server reading `scopes` follows nothing a frame names any other way.
    @Test fun theLiveSocketFollowsItsScopesInOneSubFrameOfScopes() = runBlocking {
        val sleeper = object : EngineSleeper { override suspend fun sleep(ms: Long) = awaitCancellation() }
        MockWebServer().use { server ->
            val first = CompletableDeferred<String>()
            server.dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    if (request.path?.startsWith("/v1/sync/live") != true) return MockResponse().setResponseCode(503)
                    return MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
                        override fun onMessage(webSocket: WebSocket, text: String) { first.complete(text) }
                    })
                }
            }
            Engine.memory(registry, null, Clock(), Identities(), "r_aaaaaaaaaaaa").use { engine ->
                engine.signIn("A", mapOf("probe" to false))
                HTTPTransport("http://127.0.0.1:${server.port}/", registry.version.toInt(), EngineTelemetry { }, okhttp3.OkHttpClient()).use { transport ->
                    SyncRuntime(engine, transport, Tokens().also { it.save("A", "token:A") }, "1", sleeper, listOf("probe")).use { runtime ->
                        runtime.enter()
                        assertEquals("""{"op":"sub","scopes":["self/probe"]}""", withTimeout(5_000) { first.await() })
                    }
                }
            }
        }
    }

    @Test fun aLiveSocketTheNetworkDropsIsReportedOnceByItsTransportAsUnreachable() = runBlocking {
        val events = CopyOnWriteArrayList<EngineEvent>()
        // The runtime is done with the dropped socket once it pauses to reconnect, or reconnects at once on a wake left from before the drop.
        val handled = CompletableDeferred<Unit>()
        val sleeper = object : EngineSleeper {
            override suspend fun sleep(ms: Long) { if (ms == 1L) handled.complete(Unit); awaitCancellation() }
        }
        // The phone's own sockets die, as when the system cuts a background app's network; the server stays up, so a reconnect opens quietly.
        val sockets = CopyOnWriteArrayList<java.net.Socket>()
        val client = okhttp3.OkHttpClient.Builder().socketFactory(object : javax.net.SocketFactory() {
            override fun createSocket() = java.net.Socket().also(sockets::add)
            override fun createSocket(host: String, port: Int): java.net.Socket = error("unconnected sockets only")
            override fun createSocket(host: String, port: Int, local: java.net.InetAddress, localPort: Int): java.net.Socket = error("unconnected sockets only")
            override fun createSocket(host: java.net.InetAddress, port: Int): java.net.Socket = error("unconnected sockets only")
            override fun createSocket(host: java.net.InetAddress, port: Int, local: java.net.InetAddress, localPort: Int): java.net.Socket = error("unconnected sockets only")
        }).build()
        MockWebServer().use { server ->
            val subscribed = CompletableDeferred<Unit>()
            val upgrades = AtomicInteger()
            server.dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    if (request.path?.startsWith("/v1/sync/live") != true) return MockResponse().setResponseCode(503)
                    if (upgrades.incrementAndGet() > 1) handled.complete(Unit)
                    return MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
                        override fun onMessage(webSocket: WebSocket, text: String) {
                            if (Json.parse(text)["op"] == Json.of("sub")) subscribed.complete(Unit)
                        }
                    })
                }
            }
            Engine.memory(registry, null, Clock(), Identities(), "r_aaaaaaaaaaaa", telemetry = EngineTelemetry { events.add(it) }).use { engine ->
                engine.signIn("A", mapOf("probe" to false))
                HTTPTransport("http://127.0.0.1:${server.port}/", registry.version.toInt(), EngineTelemetry { events.add(it) }, client).use { transport ->
                    SyncRuntime(engine, transport, Tokens().also { it.save("A", "token:A") }, "1", sleeper, listOf("probe")).use { runtime ->
                        runtime.enter()
                        withTimeout(5_000) { subscribed.await() }
                        sockets.forEach { it.close() }
                        withTimeout(5_000) { handled.await() }
                        engine.report(EngineOperation.shutdown, EngineOutcome.success)
                        until { events.any { it.operation == EngineOperation.shutdown } && events.any { it.operation == EngineOperation.live } }
                        assertEquals(listOf(EngineEvent(EngineOperation.live, EngineOutcome.failure, "unreachable")),
                            events.filter { it.operation == EngineOperation.live })
                    }
                }
            }
        }
    }

    @Test fun shutdownCancelsStalledLiveOutputAndItsPendingPull() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.socket.stallSend = true
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pending = fixture.pull()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            withTimeout(2_000) { socket.sending.await() }
            fixture.runtime.shutdown(1_000)
            withTimeout(1_000) { socket.closed.await(); socket.sendCancelled.await(); pending.cancelled.await() }
            assertFalse(fixture.runtime.pullerStep())
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertFalse(fixture.events.any { it.operation == EngineOperation.pull && it.outcome == EngineOutcome.failure })
        }
    }

    @Test fun aFailedPushHoldsItsRecordsBackAnsweredOrNotUntilAPushOfItsScopeIsTaken() = runBlocking {
        Fixture().use { fixture ->
            val status = fixture.engine.status.state
            val held = mapOf(product to setOf(RecordKey("card", RecordID("card0001"))))
            fixture.create()
            val numbered = async { fixture.runtime.senderStep(leaving = true) }
            val first = fixture.push(); first.answer.complete(Reply.Unreachable); assertTrue(numbered.await())
            settles(SyncStatus.Snapshot(serverSchema = 2, account = "A", sent = 1, failedPushes = held, unansweredPushes = setOf(product))) { status.value }
            val sent = fixture.engine.device.current().entries().single().json
            val malformedConflict = SyncResponse(409, Json.objectOf("serverTime" to Json.of(5_000), "as" to Json.of("A"), "error" to Json.of("gap")))
            for ((reply, unanswered, unavailable) in listOf<Triple<Reply<SyncResponse>, Set<ScopeRef>, Set<ScopeRef>>>(
                Triple(Reply.Answer(malformedConflict), emptySet(), emptySet()), Triple(Reply.Unreachable, setOf(product), emptySet()),
                Triple(Reply.Answer(SyncResponse(500)), emptySet(), setOf(product)))) {
                val step = async { fixture.runtime.senderStep(leaving = true) }
                val push = fixture.push()
                assertEquals(first.request, push.request)
                push.answer.complete(reply); assertTrue(step.await())
                settles(SyncStatus.Snapshot(serverSchema = 2, account = "A", sent = 1, failedPushes = held, unansweredPushes = unanswered,
                    unavailablePushes = unavailable)) { status.value }
                assertEquals(sent, fixture.engine.device.current().entries().single().json)
            }
            val mismatch = async { fixture.runtime.senderStep(leaving = true) }
            fixture.push().answer.complete(Reply.Answer(SyncResponse(409, Json.objectOf("serverTime" to Json.of(5_000), "epoch" to Json.of("ep-1"),
                "as" to Json.of("A"), "error" to Json.of("account-mismatch"))))); assertTrue(mismatch.await())
            settles(SyncStatus.Snapshot(serverSchema = 2, account = "A", authPaused = true, sent = 1)) { status.value }
            fixture.engine.reauthenticate()
            val taken = async { fixture.runtime.senderStep(leaving = true) }
            val push = fixture.push(); push.answer.complete(ok(push.request)); assertTrue(taken.await())
            settles(SyncStatus.Snapshot(serverSchema = 2, account = "A")) { status.value }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(emptyList<EngineEvent>(), fixture.events.filter { it.outcome != EngineOutcome.success })
        }
    }

    @Test fun aBare426OnAnyRouteIsAFailureLikeAnyOtherAndOnlyTheServersOwnStopsSync() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val pushing = async { fixture.runtime.senderStep(leaving = true) }
            fixture.push().answer.complete(Reply.Answer(SyncResponse(426))); assertTrue(pushing.await())
            fixture.transport.helloAnswer = CompletableDeferred(Reply.Answer(SyncResponse(426)))
            assertEquals(Reply.Answer(SyncResponse(426)), fixture.runtime.hello("token:A"))
            assertFalse(fixture.runtime.upgradeRequired)
            fixture.transport.helloAnswer = null
            val stopping = async { fixture.runtime.senderStep(leaving = true) }
            fixture.push().answer.complete(Reply.Answer(upgradeRequired)); assertFalse(stopping.await())
            assertTrue(fixture.runtime.upgradeRequired)
            withTimeout(2_000) { fixture.engine.status.state.first { it.upgradeRequired } }
            assertFalse(fixture.runtime.senderStep(leaving = true))
        }
        // A handshake's 426 carries no body: the live socket opens again, and the pull its failed open runs answers for the server.
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true; fixture.transport.liveRefusal = SyncResponse(426)
            fixture.runtime.enter()
            fixture.pull().answer.complete(Reply.Answer(SyncResponse(426)))
            until { fixture.transport.opening.get() >= 1 }
            fixture.runtime.enter()
            until { fixture.transport.opening.get() >= 2 }
            assertFalse(fixture.runtime.upgradeRequired)
            assertFalse(fixture.engine.status.state.value.upgradeRequired)
        }
    }

    @Test fun aSocketOpenThirtySecondsResetsTheReopenBackoffHoweverItEnds() = runBlocking {
        Fixture().use { fixture ->
            // With pulls held and nothing to push, every backoff drawn is a reopen pause, its bound 1 s shifted by `k`.
            val pauses = { fixture.identities.bounds.filter { it >= 1_000 } }
            fixture.transport.controlPulls = true; fixture.transport.liveRefusal = SyncResponse(503)
            fixture.runtime.enter(); until { pauses().size >= 1 }
            fixture.runtime.enter(); until { pauses().size >= 2 }
            fixture.transport.liveRefusal = null; fixture.transport.refuseReopen = true
            fixture.runtime.enter()
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { socket.sends.isNotEmpty() }
            val before = pauses()
            fixture.clock.wall += 31_000
            socket.fail()
            until { pauses().size > before.size }
            assertTrue("$before", before.last() >= 2_000)
            assertEquals(1_000, pauses()[before.size])
        }
    }

    // §7.5: every refused open is a reconnect, so the puller pulls once at once, but the next open waits out the socket's own
    // ladder, and a pull landing in between never cuts that wait short: a minute of a server refusing live is six opens.
    @Test fun aRefusedLiveSocketReopensOnItsOwnLadderAndThePullsItRunsNeverHurryIt() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            val start = clock.wall
            fixture.transport.liveRefusal = SyncResponse(503)
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            time.pending(999)
            // The foreground's own pull may carry the first refusal's.
            delay(100)
            var pulls = fixture.transport.pulling.get()
            val opens = mutableListOf(clock.wall - start)
            for (step in listOf(999L, 1_999, 3_999, 7_999, 15_999)) {
                time.passSleep(step)
                until { fixture.transport.opening.get() == opens.size + 1 }
                opens.add(clock.wall - start)
                pulls++
                until { fixture.transport.pulling.get() == pulls }
            }
            // The seventh open waits for the 30 s ceiling, past the minute.
            assertEquals(start + 30_995 + 29_999, time.pending(29_999))
            delay(200)
            assertEquals(listOf(0L, 999, 2_998, 6_997, 14_996, 30_995), opens)
            assertEquals(6, fixture.transport.opening.get())
            assertEquals(pulls, fixture.transport.pulling.get())
        }
    }

    // §7.5: a socket nobody wanted (the app away) opens at once when wanted again and keeps its step; a re-authentication opens it at
    // once from the first step.
    @Test fun aForegroundReopensTheRefusedSocketAtOnceKeepingItsStepAndAReauthenticationFromTheFirst() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            val start = clock.wall
            fixture.transport.liveRefusal = SyncResponse(503)
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            time.passSleep(999)
            until { fixture.transport.opening.get() == 2 }
            time.passSleep(1_999)
            until { fixture.transport.opening.get() == 3 }
            time.pending(3_999)
            fixture.runtime.leave()
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 4 }
            assertEquals(start + 2_998, clock.wall)
            time.pending(7_999)
            fixture.runtime.reauthenticate("token:A")
            until { fixture.transport.opening.get() == 5 }
            time.pending(999)
            assertEquals(start + 2_998, clock.wall)
        }
    }

    // §7.5: a re-authentication opens the socket once, at once and from the first step, though the live worker wakes while it lands.
    @Test fun aReauthenticationOpensTheSocketOnceThoughTheLiveWorkerWakesWhileItLands() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            val start = clock.wall
            fixture.transport.liveRefusal = SyncResponse(503)
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            time.pending(999)
            // The network reports itself again once the token is saved, and the live worker takes that wake before the re-authentication goes on.
            fixture.tokens.saved = {
                val woken = time.begun(EngineOperation.live)
                fixture.runtime.connectivity(true)
                runBlocking { until { time.begun(EngineOperation.live) > woken } }
            }
            fixture.runtime.reauthenticate("token:A")
            until { fixture.transport.opening.get() >= 2 }
            time.pending(999)
            assertEquals(2, fixture.transport.opening.get())
            assertEquals(start, clock.wall)
        }
    }

    // §7.5: a re-authentication with the token the opening socket carries, as a restore at launch makes, opens nothing: its drop waits out the step.
    @Test fun aReauthenticationWithTheTokenTheOpeningSocketCarriesLeavesItsLadder() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            val handshake = CompletableDeferred<Reply<LiveConnection>>()
            fixture.transport.liveAnswer = handshake
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            fixture.transport.liveAnswer = null
            fixture.runtime.reauthenticate("token:A")
            val socket = Socket()
            handshake.complete(Reply.Answer(socket))
            until { socket.sends.isNotEmpty() }
            socket.fail()
            time.pending(999)
            // The network reports itself again: a wake that changes nothing, after which the live worker sleeps out the same step.
            val slept = time.begun(EngineOperation.live)
            fixture.runtime.connectivity(true)
            until { time.begun(EngineOperation.live) > slept }
            time.pending(999)
            assertEquals(1, fixture.transport.opening.get())
        }
    }

    // §7.5: a socket already open with the token a re-authentication saves stands, and the re-authentication opens nothing more.
    @Test fun aSocketOpenWithTheReauthenticatedTokenStands() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.freshSockets = true
            // Both tokens are A's, so the server answers a hello or a pull with either as A: the first pull may go after the new token is saved.
            fixture.transport.account = "A"
            fixture.runtime.enter()
            until { fixture.transport.sockets.size == 1 && fixture.transport.sockets[0].sends.isNotEmpty() }
            // Once the new token is saved, a frame ends the old token's socket and the next opens with the new one before the re-authentication goes on.
            fixture.tokens.saved = {
                fixture.transport.sockets[0].frames.trySend(Json.objectOf("op" to Json.of("pong")))
                runBlocking { until { fixture.transport.sockets.size == 2 && fixture.transport.sockets[1].sends.isNotEmpty() } }
            }
            fixture.runtime.reauthenticate("token:A-new")
            assertTrue(fixture.transport.sockets[0].closed.isCompleted)
            assertFalse(fixture.transport.sockets[1].closed.isCompleted)
            assertEquals(2, fixture.transport.opening.get())
        }
    }

    // §7.5: the open that follows a refused one pulls every scope once it follows them, for what changed while no socket did.
    @Test fun anOpenAfterARefusedOneCatchesUpWithOnePull() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.liveRefusal = SyncResponse(503)
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            time.pending(999)
            delay(100)
            val pulls = fixture.transport.pulling.get()
            fixture.transport.liveRefusal = null
            time.passSleep(999)
            val socket = withTimeout(2_000) { fixture.transport.opened.await() }
            until { socket.sends.isNotEmpty() }
            until { fixture.transport.pulling.get() == pulls + 1 }
            delay(200)
            assertEquals(pulls + 1, fixture.transport.pulling.get())
        }
    }

    // §7.5: a close the client makes while live stays wanted opens the next socket at once and leaves the step where it was; a
    // socket the server then drops backs off from that step.
    @Test fun aCloseTheClientMakesReopensAtOnceWithoutRaisingTheStep() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.liveRefusal = SyncResponse(503)
            fixture.transport.freshSockets = true
            fixture.runtime.enter()
            until { fixture.transport.opening.get() == 1 }
            fixture.transport.liveRefusal = null
            time.passSleep(999)
            until { fixture.transport.sockets.size == 1 && fixture.transport.sockets[0].sends.isNotEmpty() }
            val opened = clock.wall
            // A re-identify ends the socket's seat while the account still wants live.
            fixture.engine.reidentify()
            withTimeout(3_000) { while (fixture.transport.sockets.size < 2 || fixture.transport.sockets[1].sends.isEmpty()) delay(5) }
            assertTrue(fixture.transport.sockets[0].closed.isCompleted)
            assertEquals(opened, clock.wall)
            fixture.transport.sockets[1].fail()
            time.pending(1_999)
            assertEquals(2, fixture.transport.sockets.size)
        }
    }

    // A seat that cannot be read (its token's storage failing) never ends the live worker: it backs off, and the socket opens once the
    // seat reads again. Each failed read is filed once, as `lifecycle` where it failed, never again as `live`.
    @Test fun anUnreadableSeatBacksTheLiveWorkerOff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.tokens.failToken = true
            fixture.runtime.enter()
            time.passSleep(999)
            time.pending(1_999)
            fixture.tokens.failToken = false
            time.passSleep(1_999)
            withTimeout(2_000) { fixture.transport.opened.await() }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(setOf(EngineOperation.lifecycle), fixture.events.filter { it.fault }.map { it.operation }.toSet())
        }
    }

    // One seat read that fails, the open live socket's, is one fault: `lifecycle`, filed where it failed, never again as `live` for the
    // socket it ended.
    @Test fun anUnreadableSeatInAnOpenSocketIsFiledOnce() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, clock = clock).use { fixture ->
            fixture.transport.freshSockets = true
            fixture.runtime.enter()
            // The socket follows its scopes and the sender and the puller rest: the socket is the next to read the seat, at the frame.
            until { fixture.transport.sockets.singleOrNull()?.sends?.isNotEmpty() == true && time.rests(EngineOperation.push) && time.rests(EngineOperation.pull) }
            val socket = fixture.transport.sockets.single()
            fixture.tokens.failNextToken.set(true)
            socket.frames.send(Json.objectOf("op" to Json.of("pong")))
            // The failed read ends the socket's step, and the worker, woken by the pull its reconnect asks for, opens the next socket.
            until { fixture.transport.sockets.size == 2 }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(listOf(EngineEvent(EngineOperation.lifecycle, EngineOutcome.failure)), fixture.events.filter { it.fault })
        }
    }

    // A seat the live worker cannot read waits even when its backoff drew no time: the worker reads the token store once a wait, never
    // in a loop whose `lifecycle` failures would crowd every other event out of the telemetry queue.
    @Test fun anUnreadableSeatWaitsOutABackoffThatDrewNoTime() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        // Each backoff draws no time and the clock moves only when the test moves it, so the worker's wait is the shortest sleep, a millisecond.
        Fixture(sleeper = time, draw = { 0 }, clock = clock).use { fixture ->
            fixture.tokens.failToken = true
            fixture.runtime.enter()
            until { time.waits(EngineOperation.live, 1) }
            val waited = time.begun(EngineOperation.live)
            time.passSleep(1)
            until { time.begun(EngineOperation.live) > waited && time.waits(EngineOperation.live, 1) }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertEquals(setOf(EngineOperation.lifecycle), fixture.events.filter { it.fault }.map { it.operation }.toSet())
        }
    }

    @Test fun typed401FailurePausesWithoutRewritingTheSentPush() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val send = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            val numbered = fixture.engine.device.current().entries().single().json
            request.answer.complete(Reply.Failed(SyncResponse(401))); assertTrue(send.await())
            assertTrue(fixture.engine.device.current().meta.member("authPaused").bool())
            assertEquals(numbered, fixture.engine.device.current().entries().single().json)
        }
    }

    @Test fun sameRuntimeLaunchRunsStartupOnce() {
        Fixture().use { fixture ->
            var copy: String? = null
            var saves = 0
            val guard = object : ForkGuardStore {
                override fun load() = copy
                override fun save(value: String) { saves++; copy = value }
            }
            fixture.runtime.launch(guard)
            val actor = fixture.engine.actor
            val snapshot = fixture.engine.snapshot()
            fixture.runtime.launch(guard)
            assertEquals(actor, fixture.engine.actor)
            assertEquals(snapshot, fixture.engine.snapshot())
            assertEquals(1, saves)
        }
    }

    @Test fun forkGuardSaveFailureReportsAndNextStartupReidentifiesWithoutLosingWork() = runBlocking {
        Fixture().use { fixture ->
            fixture.create(held = true)
            val id = fixture.engine.activeReplica()
            val bad = object : ForkGuardStore {
                override fun load(): String? = null
                override fun save(value: String) { error("secret-token/private-content") }
            }
            assertThrows(IllegalStateException::class.java) { fixture.runtime.launch(bad) }
            assertEquals(id, fixture.engine.activeReplica())
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
            val pending = fixture.engine.device.current().entries().single().json
            assertNotNull(fixture.engine.device.meta["forkGuard"])
            until { fixture.events.any { it.operation == EngineOperation.lifecycle && it.outcome == EngineOutcome.failure } }
            assertTrue(fixture.events.none { it.toString().contains("secret-token") || it.toString().contains("private-content") })
            fixture.runtime.close()
            val restarted = SyncRuntime(fixture.engine, fixture.transport, fixture.tokens, "1", products = listOf("probe"))
            try {
                var copy: String? = null
                restarted.launch(object : ForkGuardStore {
                    override fun load() = copy
                    override fun save(value: String) { copy = value }
                })
                assertNotEquals(id, fixture.engine.activeReplica())
                assertEquals(pending, fixture.engine.device.current().entries().single().json)
                assertEquals(fixture.engine.device.meta.member("forkGuard").str(), copy)
            } finally { restarted.close() }
        }
    }

    @Test fun forkGuardLoadFailureLeavesStartupUnchangedAndReportsStaticFailure() = runBlocking {
        Fixture().use { fixture ->
            fixture.create(held = true)
            val actor = fixture.engine.actor
            val before = fixture.engine.snapshot()
            assertThrows(IllegalStateException::class.java) { fixture.runtime.launch(object : ForkGuardStore {
                override fun load(): String? = error("secret-token/private-content")
                override fun save(value: String) = fail("load failed before save")
            }) }
            assertEquals(actor, fixture.engine.actor)
            assertEquals(before, fixture.engine.snapshot())
            until { fixture.events.any { it.operation == EngineOperation.lifecycle && it.outcome == EngineOutcome.failure } }
            assertTrue(fixture.events.none { it.toString().contains("secret-token") || it.toString().contains("private-content") })
        }
    }

    @Test fun tokenSaveFailureLeavesReplicaUntouchedAndReportsOnlyStaticLabels() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.tokens.failSave = true
            val before = fixture.engine.snapshot()
            val failure = runCatching { fixture.runtime.signIn("A", "secret-token/private-content") }.exceptionOrNull()
            assertTrue(failure is IllegalStateException)
            assertEquals(before, fixture.engine.snapshot())
            assertTrue(fixture.tokens.values.isEmpty())
            until { fixture.events.any { it.operation == EngineOperation.lifecycle && it.outcome == EngineOutcome.failure } }
            assertTrue(fixture.events.none { it.toString().contains("secret-token") || it.toString().contains("private-content") })
        }
    }

    @Test fun tokenDeleteFailureLeavesSignOutDurableAndStartupRetriesCredentialCleanup() = runBlocking {
        Fixture().use { fixture ->
            fixture.tokens.failDelete = true
            assertTrue(fixture.runtime.signOut().finish(SignOutChoice.keep).member("complete").bool())
            assertEquals("anon", fixture.engine.device.current().state)
            assertEquals("dormant", fixture.engine.device.replicas.single { it.account == "A" }.state)
            assertEquals("token:A", fixture.tokens.values["A"])
            until { fixture.events.any { it.operation == EngineOperation.lifecycle && it.outcome == EngineOutcome.failure } }
            assertTrue(fixture.events.none { it.toString().contains("secret-token") || it.toString().contains("private-content") })
            fixture.tokens.failDelete = false
            var copy: String? = null
            fixture.runtime.launch(object : ForkGuardStore {
                override fun load() = copy
                override fun save(value: String) { copy = value }
            })
            assertTrue(fixture.tokens.values.isEmpty())
        }
    }

    @Test fun pendingSignOutFreezesSendingAndRejectsStaleDiscardUntilCancelled() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val decision = async { fixture.runtime.signOut() }
            fixture.push().answer.complete(Reply.Unreachable)
            val question = withTimeout(2_000) { decision.await() }
            assertEquals(1, question.unsent)
            fixture.engine.commit(product, Gesture(listOf(Change.create("card", NewID.Given(RecordID("card0002")),
                mapOf("title" to Json.of("Second"))))))
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            val stale = runCatching { question.finish(SignOutChoice.discard) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signOutChanged, stale.code)
            assertEquals(2, stale.ready + stale.sent + stale.pending)
            assertEquals("A", fixture.engine.device.current().account)
            assertEquals(2, fixture.engine.device.current().entries().size)
            question.cancel()
            val resumed = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            assertEquals(2, request.request.member("intents").arr().size)
            request.answer.complete(Reply.Unreachable)
            assertTrue(resumed.await())
        }
    }

    @Test fun signOutCancelsItsActivePushWithoutReportingFailureAndTheSameRequestCanResume() = runBlocking {
        val flushing = CompletableDeferred<Unit>()
        val expired = CompletableDeferred<Unit>()
        val sleeper = object : EngineSleeper {
            override suspend fun sleep(ms: Long) {
                if (ms == Constants.SIGNOUT_FLUSH_MS.toLong()) { flushing.complete(Unit); expired.await() }
                else awaitCancellation()
            }
        }
        Fixture(sleeper = sleeper).use { fixture ->
            fixture.create(); fixture.runtime.enter()
            val request = fixture.push()
            val decision = async { fixture.runtime.signOut() }
            withTimeout(2_000) { flushing.await() }; expired.complete(Unit)
            val question = withTimeout(2_000) { decision.await() }
            withTimeout(2_000) { request.cancelled.await() }
            assertEquals(0, fixture.transport.activePushes.get())
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertEquals(emptyMap<String, Map<ScopeRef, PushFailure>>(), fixture.engine.pushFailures)
            question.cancel(); fixture.runtime.enter()
            val resumed = fixture.push()
            assertEquals(request.request, resumed.request)
            resumed.answer.complete(ok(resumed.request))
            until { fixture.engine.device.current().meta.member("ackThrough") == Json.of(1) }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertFalse(fixture.events.any { it.operation == EngineOperation.push && it.outcome == EngineOutcome.failure })
            assertTrue(fixture.runtime.signOut().finish(SignOutChoice.keep).member("complete").bool())
            assertEquals("anon", fixture.engine.device.current().state)
        }
    }

    @Test fun signOutFencesANumberedWorkerBeforeTransportAndCancellingTheAttemptReleasesItsFence() = runBlocking {
        for (cancel in listOf(false, true)) {
            val flushing = CompletableDeferred<Unit>()
            val expired = CompletableDeferred<Unit>()
            val sleeper = object : EngineSleeper {
                override suspend fun sleep(ms: Long) {
                    if (ms == Constants.SIGNOUT_FLUSH_MS.toLong()) { flushing.complete(Unit); expired.await() }
                    else awaitCancellation()
                }
            }
            Fixture(sleeper = sleeper).use { fixture ->
                val numbered = CompletableDeferred<Unit>()
                val release = java.util.concurrent.CountDownLatch(1)
                val paused = AtomicBoolean(false)
                fixture.create()
                fixture.clock.beforeReading = {
                    if (fixture.engine.lock.withLock { fixture.engine.device.current().entries().any { it.state == "sent" } } && paused.compareAndSet(false, true)) {
                        numbered.complete(Unit); release.await()
                    }
                }
                val hold = SyncRuntime::class.java.getDeclaredField("signOutHold").apply { isAccessible = true }
                val sender = async { fixture.runtime.senderStep(leaving = true) }
                try {
                    withTimeout(2_000) { numbered.await() }
                    val original = fixture.engine.nextPush()!!
                    val decision = async { fixture.runtime.signOut() }
                    withTimeout(2_000) { flushing.await() }; expired.complete(Unit)
                    until { hold.get(fixture.runtime) == "A" }
                    assertTrue(fixture.transport.pushes.tryReceive().isFailure)
                    if (cancel) {
                        decision.cancelAndJoin()
                        assertNull(hold.get(fixture.runtime))
                        release.countDown()
                    } else {
                        release.countDown()
                        val question = withTimeout(2_000) { decision.await() }
                        assertFalse(sender.await())
                        assertTrue(fixture.transport.pushes.tryReceive().isFailure)
                        assertEquals(original, fixture.engine.nextPush())
                        question.cancel()
                    }
                    val resumed = if (cancel) sender else async { fixture.runtime.senderStep(leaving = true) }
                    val request = fixture.push()
                    assertEquals(original, request.request)
                    request.answer.complete(ok(request.request))
                    assertTrue(resumed.await())
                    assertEquals(Json.of(1), fixture.engine.device.current().meta.member("ackThrough"))
                    fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
                    until { fixture.events.any { it.operation == EngineOperation.shutdown } }
                    assertFalse(fixture.events.any { it.operation == EngineOperation.push && it.outcome == EngineOutcome.failure })
                } finally { release.countDown(); sender.cancelAndJoin() }
            }
        }
    }

    // §7.4: a product hook that throws while a push result applies files `hook` once, never `push`; its entry stays sent, its scope reads
    // held back as answered, and the clock standing still, the backoff sends nothing more.
    @Test fun aHookThrowWhileAResultAppliesReportsHookOnceAndHoldsItsScope() = runBlocking {
        Fixture(draw = { it / 2 }, intentResultWrites = { _, _, _, _, _ -> error("a product bug") }).use { fixture ->
            fixture.create(); fixture.runtime.enter()
            val first = fixture.push()
            first.answer.complete(ok(first.request))
            until { fixture.events.any { it.operation == EngineOperation.hook } }
            delay(200)
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.answered)), fixture.engine.pushFailures)
            assertEquals(listOf(EngineEvent(EngineOperation.hook, EngineOutcome.failure)), fixture.events.filter { it.fault })
        }
    }

    // §7.4: a result's device write under a key the product declares no row for is the hook's failure: each one files `hook`, never
    // `push`, the scope reads held back as answered, and the push goes again on the backoff's ladder, not at every turn of the sender.
    @Test fun aResultWritingAnUndeclaredDeviceRowBacksOffAsTheHooksFailure() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock,
            intentResultWrites = { _, _, _, _, _ -> listOf(DeviceWrite("undeclared", Json.of(1))) }).use { fixture ->
            // The first pull's epoch kicks the sender as it lands, so once that pull has ended the kick is behind it, before there is
            // anything to push.
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            fixture.create()
            val pushes = cadence(time, clock, EngineOperation.push, fixture.transport.pushing::get) {
                fixture.transport.pushes.tryReceive().getOrNull()?.let { it.answer.complete(ok(it.request)) }
            }
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), pushes)
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.answered)), fixture.engine.pushFailures)
            settles(List(5) { EngineEvent(EngineOperation.hook, EngineOutcome.failure) }) { fixture.events.filter { it.fault } }
        }
    }

    // A sender step that throws what it did not expect files `push` once a step, and the push goes again on the sender's backoff ladder.
    @Test fun aSenderStepThatThrowsBacksOffOnTheSendersLadder() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            // The first pull's epoch kicks the sender as it lands, so once that pull has ended the kick is behind it, before there is
            // anything to push.
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            fixture.transport.failPush = true
            fixture.create()
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), cadence(time, clock, EngineOperation.push, fixture.transport.pushing::get))
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.answered)), fixture.engine.pushFailures)
            settles(List(5) { EngineEvent(EngineOperation.push, EngineOutcome.failure) }) { fixture.events.filter { it.fault } }
        }
    }

    // A store failure as a push result applies is filed once, as `storage` by the transaction, never again as `push`, and the push goes
    // again on the sender's backoff ladder.
    @Test fun aStoreFailureWhileAResultAppliesFilesStorageOnceAndBacksOff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        val engine = AtomicReference<Engine>()
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock,
            intentResultWrites = { _, _, _, _, _ -> engine.get().failNextCommit(); emptyList() }).use { fixture ->
            engine.set(fixture.engine)
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            fixture.create()
            val pushes = cadence(time, clock, EngineOperation.push, fixture.transport.pushing::get) {
                fixture.transport.pushes.tryReceive().getOrNull()?.let { it.answer.complete(ok(it.request)) }
            }
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), pushes)
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.answered)), fixture.engine.pushFailures)
            settles(List(5) { EngineEvent(EngineOperation.storage, EngineOutcome.failure, "store-failure") }) { fixture.events.filter { it.fault } }
        }
    }

    // A puller step that throws what it did not expect files `pull` once a step, keeps its scopes wanted, and the puller goes again on its
    // own backoff ladder.
    @Test fun aPullerStepThatThrowsBacksOffAndKeepsItsScopesWanted() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.failPull = true
            fixture.runtime.enter()
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), cadence(time, clock, EngineOperation.pull, fixture.transport.pulling::get))
            settles(List(5) { EngineEvent(EngineOperation.pull, EngineOutcome.failure) }) { fixture.events.filter { it.fault } }
        }
    }

    // A return to the foreground or to the network kicks the backoffs before it lets a step start, so a step that starts as it lands and fails keeps the backoff its failure set.
    @Test fun aStepThatStartsAsAReturnLandsKeepsItsBackoff() = runBlocking {
        for (network in listOf(false, true)) {
            val clock = Clock()
            val time = VirtualTime(clock)
            Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
                fixture.transport.failPull = true
                if (network) { fixture.runtime.connectivity(false); fixture.runtime.enter() }
                until { time.rests(EngineOperation.pull) }
                val returning = Thread.currentThread()
                val once = AtomicBoolean(true)
                // As the return reads the clock for its kicks, a commit wakes the puller, and the return goes on once the puller has ended that turn: it pulled, and failed, only if the return already let it.
                clock.beforeReading = {
                    if (Thread.currentThread() === returning && once.compareAndSet(true, false)) {
                        val ended = time.turnsEnded(EngineOperation.pull)
                        fixture.create()
                        runBlocking { until { time.turnsEnded(EngineOperation.pull) > ended } }
                    }
                }
                if (network) fixture.runtime.connectivity(true) else fixture.runtime.enter()
                assertEquals(if (network) "a return to the network" else "a return to the foreground", listOf(0L, 1_000, 3_000, 7_000, 15_000),
                    cadence(time, clock, EngineOperation.pull, fixture.transport.pulling::get))
            }
        }
    }

    // The change collector's first clock read waits until the first pull has failed, so a kick it made for the fixture's sign-in would land after that failure: the sign-in starts the puller's backoff over as it is made, and the failure's backoff stands.
    @Test fun aSignInHeardAfterAFailedPullLeavesItsBackoff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        val failed = java.util.concurrent.CountDownLatch(1)
        val held = AtomicBoolean(false)
        clock.beforeReading = { if (Thread.currentThread().name.contains("@sync#") && held.compareAndSet(false, true)) failed.await(2, java.util.concurrent.TimeUnit.SECONDS) }
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.failPull = true
            fixture.runtime.enter()
            until { fixture.transport.pulling.get() == 1 && time.rests(EngineOperation.pull) }
            failed.countDown()
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), cadence(time, clock, EngineOperation.pull, fixture.transport.pulling::get))
        }
    }

    // The change collector's first clock read waits until the first push has failed, so a kick it made for the fixture's sign-in or a commit would land after that failure: each starts the sender's backoff over as it is made, and the failure's backoff stands.
    @Test fun aCommitHeardAfterAFailedPushLeavesItsBackoff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        val failed = java.util.concurrent.CountDownLatch(1)
        val held = AtomicBoolean(false)
        clock.beforeReading = { if (Thread.currentThread().name.contains("@sync#") && held.compareAndSet(false, true)) failed.await(2, java.util.concurrent.TimeUnit.SECONDS) }
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            // The first pull's epoch kicks the sender as it lands, so once that pull has ended the kick is behind it, before there is
            // anything to push.
            fixture.transport.freshSockets = true
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            // Offline, the commit is pushed once the network returns, whichever wake reaches the sender first.
            fixture.runtime.connectivity(false)
            fixture.transport.failPush = true
            fixture.create()
            fixture.runtime.connectivity(true)
            until { fixture.transport.pushing.get() == 1 && time.rests(EngineOperation.push) }
            failed.countDown()
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), cadence(time, clock, EngineOperation.push, fixture.transport.pushing::get))
        }
    }

    // A store failure as a pull's answer applies is filed once, as `storage` by the transaction, never again as `pull`, and the puller goes
    // again on its own backoff ladder.
    @Test fun aStoreFailureWhileAPullAppliesFilesStorageOnceAndBacksOff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val pulls = cadence(time, clock, EngineOperation.pull, fixture.transport.pulling::get) {
                fixture.transport.pulls.tryReceive().getOrNull()?.let { fixture.engine.failNextCommit(); it.answer.complete(pages(it.request, more = false)) }
            }
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000), pulls)
            settles(List(5) { EngineEvent(EngineOperation.storage, EngineOutcome.failure, "store-failure") }) { fixture.events.filter { it.fault } }
        }
    }

    // A storage sweep that fails is filed once, as `storage` by its transaction, and the sweep goes again on its own backoff ladder.
    @Test fun aFailedStorageSweepFilesOnceAndBacksOff() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            // Every sweep that runs takes the store failure armed for it; the test arms the next one at each turn.
            val store = fixture.engine.store as MemoryStore
            var armed = 0
            fun waiting() = fixture.engine.lock.withLock { store.failNextCommit }
            // The sweep that runs as the runtime starts finds the store well.
            until { time.rests(EngineOperation.storage) }
            val sweeps = cadence(time, clock, EngineOperation.storage, { armed - if (waiting()) 1 else 0 }, first = 0) { if (!waiting()) { fixture.engine.failNextCommit(); armed++ } }
            assertEquals(listOf(1_000L, 2_000, 4_000, 8_000), sweeps)
            settles(List(4) { EngineEvent(EngineOperation.storage, EngineOutcome.failure, "store-failure") }) { fixture.events.filter { it.fault } }
        }
    }

    // A token store that fails in a sender step is filed once, as `lifecycle` where it failed, never again as `push`, though the failure
    // reaches the sender's worker as a copy coroutines made of it.
    @Test fun aTokenStoreFailureInASenderStepFilesLifecycleNeverPush() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            val wait = SyncRuntime::class.java.getDeclaredField("wait").apply { isAccessible = true }.get(fixture.runtime) as SenderWait
            fixture.tokens.failToken = true
            fixture.create()
            until { wait.k > 0 }
            fixture.engine.report(EngineOperation.shutdown, EngineOutcome.success)
            until { fixture.events.any { it.operation == EngineOperation.shutdown } }
            assertTrue(fixture.events.any { it.fault && it.operation == EngineOperation.lifecycle })
            assertEquals(emptyList<EngineEvent>(), fixture.events.filter { it.fault && it.operation == EngineOperation.push })
        }
    }

    // A token store that stays broken is read, and filed as `lifecycle`, on the puller's backoff ladder, not at every turn of the puller.
    @Test fun aBrokenTokenStoreIsReadOnThePullersLadder() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            until { time.rests(EngineOperation.pull) }
            val before = fixture.tokens.reads.get()
            fixture.tokens.failToken = true
            // The fixture's sign-in wakes the puller, after starting its backoff over, and that wake may land after the store broke: the
            // first read comes then or at the puller's next turn, and the ladder runs from it.
            val reads = cadence(time, clock, EngineOperation.pull, { fixture.tokens.reads.get() - before }, first = 0)
            assertEquals(listOf(0L, 1_000, 3_000, 7_000, 15_000).map { it + reads.first() }.filter { it <= 15_000 }, reads)
            settles(List(reads.size) { EngineEvent(EngineOperation.lifecycle, EngineOutcome.failure) }) { fixture.events.filter { it.fault } }
        }
    }

    // A return to the foreground starts the puller's backoff over, as it does the sender's: the pull goes at once.
    @Test fun aReturnToTheForegroundPullsAtOnceAfterFailedPulls() = runBlocking {
        val clock = Clock()
        val time = VirtualTime(clock)
        Fixture(sleeper = time, draw = { it - 1 }, clock = clock).use { fixture ->
            val start = clock.wall
            // Each open is a socket of its own, so the return opens a live socket that stays open and no reconnect asks the puller.
            fixture.transport.freshSockets = true
            fixture.transport.failPull = true
            fixture.runtime.enter()
            until { fixture.transport.pulling.get() == 1 && time.rests(EngineOperation.pull) }
            time.turn(EngineOperation.pull)
            until { fixture.transport.pulling.get() == 2 && time.rests(EngineOperation.pull) }
            fixture.transport.failPull = false
            fixture.runtime.leave()
            fixture.runtime.enter()
            until { fixture.transport.pulling.get() >= 3 }
            assertEquals(1_000L, clock.wall - start)
        }
    }

    // A doubted scope whose pull throws keeps its doubt: its next check is scheduled as after any pull of it.
    @Test fun aDoubtedScopeWhosePullThrowsKeepsItsDoubtSchedule() = runBlocking {
        // Each draw falls just short of its bound: on a still clock the check is not due again, so a later pull a wake starts leaves it be.
        Fixture(draw = { it - 1 }).use { fixture ->
            fixture.engine.lock.withLock { fixture.engine.doubts.end(product, fixture.clock.wall) { 0 } }
            fixture.transport.failPull = true
            fixture.runtime.enter()
            until { fixture.transport.pulling.get() >= 1 }
            settles(listOf(product)) { fixture.engine.lock.withLock { fixture.engine.doubts.due(Long.MAX_VALUE) } }
        }
    }

    // A step that failed in a way it did not expect leaves a clock-skew hold where it ends, and a kick still cannot cut it short.
    @Test fun aStepFailureKeepsAClockSkewHold() {
        val wait = SenderWait()
        wait.results(listOf("clock-skew"), 100, { it - 1 })
        wait.failed(500, { it - 1 })
        assertEquals(1_099L, wait.until)
        wait.kick(600)
        assertEquals(1_099L, wait.until)
    }

    // §7.4: a return to the foreground while the leave push is in flight is a kick (wake now, k := 0): the leave push's end does not
    // put back the backoff it found, and the sender pushes again at once.
    @Test fun aReturnDuringTheLeavePushKeepsItsKick() = runBlocking {
        Fixture(draw = { it - 1 }).use { fixture ->
            fixture.runtime.enter()
            until { fixture.engine.device.current().meta["serverEpoch"] == Json.of("ep-1") && fixture.runtime.pulls.value.ended >= 1 }
            fixture.create()
            fixture.push().answer.complete(Reply.Unreachable)
            val wait = SyncRuntime::class.java.getDeclaredField("wait").apply { isAccessible = true }.get(fixture.runtime) as SenderWait
            until { synchronized(wait) { wait.k == 1 } }
            val leaving = async(Dispatchers.Default) { fixture.runtime.leave() }
            val leavePush = fixture.push()
            fixture.runtime.enter()
            leavePush.answer.complete(Reply.Unreachable)
            leaving.await()
            assertNotNull(withTimeoutOrNull(1_500) { fixture.transport.pushes.receive() })
        }
    }

    // A return to the foreground or a change of network on an engine already closed does nothing, and throws nothing at its caller.
    @Test fun enterAndConnectivityOnAClosedEngineThrowNothing() = runBlocking {
        Fixture().use { fixture ->
            fixture.engine.close()
            assertNull(runCatching { fixture.runtime.enter() }.exceptionOrNull())
            assertNull(runCatching { fixture.runtime.connectivity(false) }.exceptionOrNull())
        }
    }

    // §7.4: a product hook that throws as numbering refuses an entry that outgrew a request files `hook` for each attempt, never `push`, and
    // the entry stays ready. The epoch the first pull learns kicks the sender, so there may be more than one attempt.
    @Test fun aHookThrowWhileNumberingReportsHookNeverPush() = runBlocking {
        Fixture(draw = { it / 2 }, pushMaxBytes = 600, intentResultWrites = { _, _, _, _, _ -> error("a product bug") }).use { fixture ->
            assertTrue(fixture.create() is CommitOutcome.Committed)
            // The entry outgrows a request after its commit, as a registry change can make it.
            fixture.engine.write { replica -> replica.entries().single().let { entry ->
                entry.json = Json.parse(entry.json.jcs.replace("\"Title\"", "\"" + "x".repeat(1_000) + "\"").encodeToByteArray()) } }
            fixture.runtime.enter()
            until { fixture.events.any { it.operation == EngineOperation.hook } }
            delay(200)
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
            assertEquals(setOf(EngineEvent(EngineOperation.hook, EngineOutcome.failure)), fixture.events.filter { it.fault }.toSet())
        }
    }

    @Test fun aGenuineBackgroundPushExceptionStillReportsFailureAndRetainsItsRetry() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.failPush = true
            fixture.create(); fixture.runtime.enter()
            until { fixture.events.any { it.operation == EngineOperation.push && it.outcome == EngineOutcome.failure } }
            assertEquals("sent", fixture.engine.device.current().entries().single().state)
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.answered)), fixture.engine.pushFailures)
            val request = fixture.engine.nextPush()!!
            fixture.transport.failPush = false
            fixture.runtime.enter()
            val resumed = fixture.push()
            assertEquals(request, resumed.request)
            resumed.answer.complete(ok(resumed.request))
            until { fixture.engine.device.current().meta.member("ackThrough") == Json.of(1) }
            until { fixture.engine.pushFailures.isEmpty() }
        }
    }

    @Test fun explicitUnsubscribeForgetsCachedTreeAndItsCursor() {
        Fixture(bound = false).use { fixture ->
            val tree = ScopeRef.tree("b_00000001")
            fixture.engine.subscribe(tree)
            fixture.engine.reconcile(setOf(tree))
            fixture.engine.write(EngineOperation.pull) { replica ->
                replica.cursors[tree.text] = Json.objectOf("booted" to Json.of(true), "cursor" to Json.Null)
                fixture.engine.store.put(replica.id, tree, Row(RecordKey("tag", RecordID("tag00001")),
                    Lattice(Life("alive", Stamp("1:0:server")), Stamp("1:0:server")), seq = 1))
            }
            assertTrue(tree in fixture.engine.subscriptions(listOf("probe")))
            fixture.engine.unsubscribe(tree)
            assertTrue(fixture.engine.subscriptions(listOf("probe")).isEmpty())
            assertNull(fixture.engine.device.current().cursors[tree.text])
            assertTrue(fixture.engine.store.rows(fixture.engine.activeReplica(), tree).isEmpty())
            assertTrue(fixture.engine.read(tree) { it.firstPullComplete() })
        }
    }

    @Test fun governingDeleteRemovesAutomaticTreeSubscriptionsAfterReconcile() {
        Fixture().use { fixture ->
            val id = RecordID("b_00000001")
            fixture.engine.commit(product, Gesture(listOf(Change.create("board", NewID.Given(id)))))
            val scopes = fixture.engine.subscriptions(listOf("probe"))
            assertEquals(setOf(product, ScopeRef.tree(id.string!!), ScopeRef.overlay(id.string!!)), scopes)
            fixture.engine.reconcile(scopes)
            fixture.engine.commit(product, Gesture(listOf(Change.delete("board", id))))
            assertEquals(setOf(product), fixture.engine.subscriptions(listOf("probe")))
        }
    }

    @Test fun staleHelloUpgradeStillStopsTheReauthenticatedClientWithoutPausingIt() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val hello = async { fixture.runtime.hello("token:A") }
            withTimeout(2_000) { fixture.transport.hellos.receive() }
            fixture.transport.helloAnswer = CompletableDeferred(helloResponse(schema = 5))
            fixture.runtime.reauthenticate("token:A-new")
            until { fixture.engine.read(product) { it.serverSchema() } == 5L }
            answer.complete(Reply.Failed(upgradeRequired))
            hello.await()
            assertTrue(fixture.runtime.upgradeRequired)
            assertFalse(fixture.engine.device.current().meta.member("authPaused").bool())
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
            assertEquals(5L, fixture.engine.read(product) { it.serverSchema() })
        }
    }

    @Test fun stalePushUpgradeStopsNewAccountWithoutApplyingOldResults() = runBlocking {
        Fixture().use { fixture ->
            fixture.create()
            val send = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            fixture.engine.signOut("keep")
            fixture.tokens.save("B", "token:B"); fixture.engine.signIn("B", mapOf("probe" to false))
            fixture.create()
            val before = fixture.engine.device.current().json()
            request.answer.complete(Reply.Failed(upgradeRequired))
            assertFalse(send.await())
            assertTrue(fixture.runtime.upgradeRequired)
            assertEquals(before, fixture.engine.device.current().json())
            assertFalse(fixture.runtime.senderStep(leaving = true))
        }
    }

    @Test fun stalePullUpgradeStopsNewAccountWithoutApplyingOldPages() = runBlocking {
        Fixture().use { fixture ->
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val request = fixture.pull()
            fixture.engine.signOut("keep")
            fixture.tokens.save("B", "token:B"); fixture.engine.signIn("B", mapOf("probe" to false))
            val before = fixture.engine.device.current().json()
            request.answer.complete(Reply.Failed(upgradeRequired))
            until { fixture.runtime.upgradeRequired }
            assertEquals(before, fixture.engine.device.current().json())
            assertFalse(fixture.runtime.pullerStep())
        }
    }

    @Test fun injectedRequestDeadlineCancelsStalledPushAndPreservesItsExactRetry() = runBlocking {
        val elapsed = CompletableDeferred<Unit>()
        val sleeper = object : EngineSleeper {
            override suspend fun sleep(ms: Long) { if (ms == Constants.REQUEST_TIMEOUT_MS.toLong()) elapsed.await() else awaitCancellation() }
        }
        Fixture(sleeper = sleeper).use { fixture ->
            fixture.create()
            val sending = async { fixture.runtime.senderStep(leaving = true) }
            val request = fixture.push()
            val numbered = fixture.engine.device.current().entries().single().json
            elapsed.complete(Unit)
            assertTrue(withTimeout(2_000) { sending.await() })
            withTimeout(2_000) { request.cancelled.await() }
            assertEquals(numbered, fixture.engine.device.current().entries().single().json)
            assertEquals(0, fixture.transport.activePushes.get())
            assertEquals(mapOf(fixture.engine.activeReplica() to mapOf(product to PushFailure.unanswered)), fixture.engine.pushFailures)
        }
    }

    @Test fun helloFailuresUseLifecycleCodesAndKeepTheDurablePendingSignIn() = runBlocking {
        for ((response, code) in listOf(SyncResponse(401) to EngineError.Code.unauthenticated, SyncResponse(503) to EngineError.Code.unreachable,
            SyncResponse(426) to EngineError.Code.unreachable, upgradeRequired to EngineError.Code.upgradeRequired)) {
            Fixture(bound = false).use { fixture ->
                fixture.transport.helloAnswer = CompletableDeferred(Reply.Failed(response))
                val failure = runCatching { fixture.runtime.signIn("A", "token:A") }.exceptionOrNull()
                assertTrue("$response", failure is EngineError)
                assertEquals(code, (failure as EngineError).code)
                assertEquals(code == EngineError.Code.upgradeRequired, fixture.runtime.upgradeRequired)
                assertEquals("anon", fixture.engine.device.current().state)
                assertEquals(Json.of("A"), fixture.engine.device.meta.member("pendingSignIn").member("account"))
                assertEquals("token:A", fixture.tokens.token("A"))
            }
        }
    }

    @Test fun beginningSignInReleasesUndoBeforeTheHelloEvenWhenTheHelloNeverAnswers() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create(held = true)
            assertEquals(1, fixture.engine.undoOffers().size)
            fixture.transport.helloAnswer = CompletableDeferred()
            val pending = async { fixture.runtime.signIn("A", "token:A") }
            withTimeout(2_000) { fixture.transport.hellos.receive() }
            assertTrue(fixture.engine.undoOffers().isEmpty())
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
            assertEquals(Json.of("A"), fixture.engine.device.meta.member("pendingSignIn").member("account"))
            pending.cancelAndJoin()
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
        }
    }

    @Test fun pendingSignInResumesWithItsSavedTokenAfterAnUnreachableHello() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            val work = fixture.engine.device.current().entries().single().json
            fixture.transport.helloAnswer = CompletableDeferred(Reply.Unreachable)
            val failure = runCatching { fixture.runtime.signIn("A", "token:A") }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.unreachable, failure.code)
            fixture.transport.helloAnswer = null
            assertTrue(fixture.runtime.resumeSignIn()!!.isComplete)
            assertEquals("A", fixture.engine.device.current().account)
            assertEquals(work.with("lineage" to Json.of("A")), fixture.engine.device.current().entries().single().json)
            assertNull(fixture.engine.device.meta["pendingSignIn"])
            assertNull(fixture.runtime.resumeSignIn())
        }
    }

    @Test fun replacedPendingSignInRejectsItsLateHelloWithoutChangingTheNewAccount() = runBlocking {
        Fixture(bound = false).use { fixture ->
            val first = CompletableDeferred<Reply<SyncResponse>>()
            val second = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = first
            val old = async { runCatching { fixture.runtime.signIn("A", "token:A") } }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            fixture.transport.helloAnswer = second
            val replacement = async { fixture.runtime.signIn("B", "token:B") }
            assertEquals("token:B", withTimeout(2_000) { fixture.transport.hellos.receive() })
            second.complete(helloResponse("B", 5)); assertTrue(replacement.await().isComplete)
            val before = fixture.engine.device.current().json()
            first.complete(helloResponse("A", 6))
            val failure = old.await().exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signInEnded, failure.code)
            fun withoutClock(value: Json) = value.with("meta" to value.member("meta").with(
                "clockReading" to null, "offsetSamples" to null, "serverOffsetMs" to null))
            assertEquals(withoutClock(before), withoutClock(fixture.engine.device.current().json()))
            assertEquals("B", fixture.engine.device.current().account)
            assertEquals(5L, fixture.engine.read(product) { it.serverSchema() })
            assertNull(fixture.tokens.token("A"))
            assertEquals("token:B", fixture.tokens.token("B"))
        }
    }

    @Test fun signInRequiresEveryLineageAnswerAndKeepsItsDecisionUntilAnswered() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create(held = true)
            fixture.transport.holdsRecords = true
            val session = fixture.runtime.signIn("A", "token:A")
            assertFalse(session.isComplete)
            assertEquals(mapOf("card" to 1), session.decisions.single().count)
            assertEquals("ready", fixture.engine.device.current().entries().single().state)
            val before = fixture.engine.snapshot()
            val failure = runCatching { session.complete(emptyMap()) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.decisionMissing, failure.code)
            assertEquals("probe", failure.product)
            assertEquals(before, fixture.engine.snapshot())
            session.complete(mapOf("probe" to LineageAnswer.add))
            assertTrue(session.isComplete)
            assertEquals("A", fixture.engine.device.current().account)
            assertNull(fixture.engine.device.meta["pendingSignIn"])
        }
    }

    @Test fun changedSignInCountRequiresANewSessionBeforeItsLineageAnswerCanApply() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            val old = fixture.runtime.signIn("A", "token:A")
            fixture.engine.commit(product, Gesture(listOf(Change.create("card", NewID.Given(RecordID("card0002")),
                mapOf("title" to Json.of("Second"))))))
            val before = fixture.engine.snapshot()
            val changed = runCatching { old.complete(mapOf("probe" to LineageAnswer.add)) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signInChanged, changed.code)
            assertFalse(old.isComplete)
            assertEquals(before, fixture.engine.snapshot())
            val resumed = fixture.runtime.resumeSignIn()!!
            assertEquals(mapOf("card" to 2), resumed.decisions.single().count)
            resumed.complete(mapOf("probe" to LineageAnswer.add))
            assertTrue(resumed.isComplete)
            assertEquals(listOf("A", "A"), fixture.engine.device.current().entries().map { it.json.member("lineage").str() })
            val ended = runCatching { old.complete(mapOf("probe" to LineageAnswer.discard)) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signInEnded, ended.code)
            assertEquals(2, fixture.engine.device.current().entries().size)
        }
    }

    @Test fun cancelledSignInLeavesItsDurablePendingAccountAndCredentialForResume() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            val cancelled = fixture.runtime.signIn("A", "token:A")
            val before = fixture.engine.snapshot()
            cancelled.cancel()
            assertEquals(before, fixture.engine.snapshot())
            assertEquals("token:A", fixture.tokens.token("A"))
            val ended = runCatching { cancelled.complete(mapOf("probe" to LineageAnswer.add)) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signInEnded, ended.code)
            val resumed = fixture.runtime.resumeSignIn()!!
            resumed.complete(mapOf("probe" to LineageAnswer.discard))
            assertTrue(resumed.isComplete)
            assertEquals("A", fixture.engine.device.current().account)
            assertTrue(fixture.engine.device.current().entries().isEmpty())
            assertNull(fixture.engine.device.meta["pendingSignIn"])
        }
    }

    @Test fun abandoningAnAppSignInClearsItsResumeCredentialAndKeepsAnonymousWork() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            val session = fixture.runtime.signIn("A", "token:A")
            val work = fixture.engine.device.current().entries().single().json
            session.cancel()
            assertFalse(fixture.runtime.abandonSignIn("A", "token:A"))
            assertNull(fixture.engine.device.meta["pendingSignIn"])
            assertNull(fixture.tokens.token("A"))
            assertNull(fixture.runtime.resumeSignIn())
            assertEquals("anon", fixture.engine.device.current().state)
            assertEquals(work, fixture.engine.device.current().entries().single().json)
        }
    }

    @Test fun anAbandonedStalledHelloCannotSelectItsAccountWhenItEventuallyAnswers() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            val answer = CompletableDeferred<Reply<SyncResponse>>()
            fixture.transport.helloAnswer = answer
            val pending = async { runCatching { fixture.runtime.signIn("A", "token:A") } }
            assertEquals("token:A", withTimeout(2_000) { fixture.transport.hellos.receive() })
            val work = fixture.engine.device.current().entries().single().json
            assertFalse(fixture.runtime.abandonSignIn("A", "token:A"))
            answer.complete(Reply.Answer(SyncResponse(200, Json.objectOf("serverTime" to Json.of(5_000),
                "epoch" to Json.of("ep-1"), "as" to Json.of("A"), "schema" to Json.of(2), "minSchema" to Json.of(2),
                "holdsRecords" to Json.objectOf("probe" to Json.of(false))))))
            assertEquals(EngineError.Code.signInEnded, (pending.await().exceptionOrNull() as EngineError).code)
            assertEquals("anon", fixture.engine.device.current().state)
            assertEquals(work, fixture.engine.device.current().entries().single().json)
        }
    }

    @Test fun abandoningAnOldTokenCannotCancelANewerAttemptForTheSameAccount() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            fixture.runtime.signIn("A", "token:A")
            fixture.tokens.save("A", "replacement:A")
            val before = fixture.engine.snapshot()
            assertFalse(fixture.runtime.abandonSignIn("A", "token:A"))
            assertEquals(before, fixture.engine.snapshot())
            assertEquals("replacement:A", fixture.tokens.token("A"))
            assertEquals(Json.of("A"), fixture.engine.device.meta.member("pendingSignIn").member("account"))
        }
    }

    @Test fun aCompletedSignInWinsALateAppCancellationAndKeepsItsCredential() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            val session = fixture.runtime.signIn("A", "token:A")
            session.complete(mapOf("probe" to LineageAnswer.add))
            val before = fixture.engine.snapshot()
            assertTrue(fixture.runtime.abandonSignIn("A", "token:A"))
            assertEquals(before, fixture.engine.snapshot())
            assertEquals("token:A", fixture.tokens.token("A"))
            assertEquals("A", fixture.engine.device.current().account)
        }
    }

    @Test fun failedCredentialDeletionDoesNotResumeAnAbandonedSignInOrLoseItsWork() = runBlocking {
        Fixture(bound = false).use { fixture ->
            fixture.create()
            fixture.transport.holdsRecords = true
            fixture.runtime.signIn("A", "token:A")
            val work = fixture.engine.device.current().entries().single().json
            fixture.tokens.failDelete = true
            assertNotNull(runCatching { fixture.runtime.abandonSignIn("A", "token:A") }.exceptionOrNull())
            assertNull(fixture.engine.device.meta["pendingSignIn"])
            assertEquals("anon", fixture.engine.device.current().state)
            assertEquals(work, fixture.engine.device.current().entries().single().json)
            fixture.tokens.failDelete = false
            assertFalse(fixture.runtime.abandonSignIn("A", "token:A"))
            assertNull(fixture.tokens.token("A"))
        }
    }

    @Test fun replacedSignOutCannotFinishOrCancelTheNewSessionsSenderHold() = runBlocking {
        Fixture().use { fixture ->
            val replaced = fixture.runtime.signOut()
            assertEquals(0, replaced.unsent)
            fixture.create()
            val current = fixture.runtime.signOut()
            assertEquals(1, current.ready)
            val ended = runCatching { replaced.finish(SignOutChoice.keep) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signOutEnded, ended.code)
            replaced.cancel()
            assertFalse(fixture.runtime.senderStep(leaving = true))
            assertTrue(fixture.transport.pushes.tryReceive().isFailure)
            assertEquals("A", fixture.engine.device.current().account)
            assertTrue(current.finish(SignOutChoice.keep).member("complete").bool())
            assertEquals(listOf(DormantReplica("A", ready = 1, sent = 0, pending = 0)), fixture.engine.dormantReplicas())
            assertEquals("anon", fixture.engine.device.current().state)
            assertTrue(fixture.engine.discardDormant("A"))
            assertFalse(fixture.engine.discardDormant("A"))
            assertTrue(fixture.engine.dormantReplicas().isEmpty())
        }
    }

    @Test fun changedPendingDeviceValueRejectsDiscardUntilItIsCountedAgain() = runBlocking {
        Fixture(pendingDeviceWork = { _, rows -> rows.keys.toList() }).use { fixture ->
            fixture.engine.commit(product, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf("revision" to Json.of(1))))))
            val old = fixture.runtime.signOut()
            assertEquals(1, old.pending)
            assertEquals(1, old.unsent)
            fixture.engine.commit(product, Gesture(emptyList(), local = listOf(DeviceWrite("rack", Json.objectOf("revision" to Json.of(2))))))
            val before = fixture.engine.snapshot()
            val changed = runCatching { old.finish(SignOutChoice.discard) }.exceptionOrNull() as EngineError
            assertEquals(EngineError.Code.signOutChanged, changed.code)
            assertEquals(1, changed.pending)
            assertEquals(before, fixture.engine.snapshot())
            val current = fixture.runtime.signOut()
            assertTrue(current.finish(SignOutChoice.discard).member("complete").bool())
            assertNull(fixture.tokens.token("A"))
            assertTrue(fixture.engine.device.replicas.none { it.account == "A" })
            assertEquals("anon", fixture.engine.device.current().state)
        }
    }
    @Test fun reidentificationWhileSignOutIsOpenKeepsItsHoldAndAllowsKeep() = runBlocking {
        Fixture().use { fixture ->
            fixture.runtime.connectivity(false)
            fixture.create()
            val session = fixture.runtime.signOut()
            val replica = fixture.engine.activeReplica()
            fixture.engine.reidentify()
            assertNotEquals(replica, fixture.engine.activeReplica())
            assertEquals(1, session.ready)
            assertTrue(session.finish(SignOutChoice.keep).member("complete").bool())
            assertEquals("anon", fixture.engine.device.current().state)
            assertEquals(1, fixture.engine.dormantReplicas().single().ready)
        }
    }

    @Test fun dueDoubtKeepsItsDeadlineUntilAPullActuallyStartsAndReschedulesOnFailure() {
        val doubts = Doubts()
        val tree = ScopeRef.tree("b_00000001")
        doubts.end(tree, 100) { 20 }
        assertEquals(emptyList<ScopeRef>(), doubts.due(119))
        assertEquals(listOf(tree), doubts.due(120))
        assertEquals(listOf(tree), doubts.due(130))
        doubts.pulling(tree)
        assertTrue(doubts.due(130).isEmpty())
        doubts.repulled(tree, 140) { 40 }
        assertEquals(listOf(tree), doubts.due(180))
    }

    @Test fun rowsEndingDoubtRestartTheFollowedStretchBeforeItsBackoffCanReset() {
        val doubts = Doubts()
        val tree = ScopeRef.tree("b_00000001")
        doubts.followed(tree, 0)
        val bounds = mutableListOf<Int>()
        val draw: (Int) -> Int = { bound -> bounds.add(bound); 0 }
        doubts.end(tree, 10, draw)
        doubts.rows(tree, 20)
        doubts.end(tree, 30, draw)
        doubts.rows(tree, 40)
        doubts.unfollowed(tree, 30_040)
        doubts.end(tree, 30_050, draw)
        assertEquals(listOf(1_000, 2_000, 1_000), bounds)
    }

    @Test fun scheduledDoubtRepullPullsItsScopeAloneBesideOtherSubscribedScopes() = runBlocking {
        Fixture().use { fixture ->
            val tree = ScopeRef.tree("b_00000001")
            fixture.engine.subscribe(tree)
            fixture.engine.lock.withLock { fixture.engine.doubts.end(tree, fixture.clock.wall, fixture.engine::draw) }
            fixture.transport.controlPulls = true
            fixture.runtime.enter()
            val ordinary = fixture.pull()
            assertEquals(listOf("self/overlay/b_00000001", product.text), ordinary.request.member("scopes").arr().map { it.member("scope").str() })
            ordinary.answer.complete(Reply.Unreachable)
            val repull = fixture.pull()
            assertEquals(listOf(tree.text), repull.request.member("scopes").arr().map { it.member("scope").str() })
            repull.answer.complete(Reply.Unreachable)
            Unit
        }
    }

}
