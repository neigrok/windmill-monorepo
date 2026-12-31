package works.windmill.app

import java.io.File
import java.security.GeneralSecurityException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.AppleStand
import works.windmill.app.account.AppleWalkEnd
import works.windmill.app.account.AppleWalkKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.Person
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiPasses
import works.windmill.app.events.EventKeeper
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AccountProgress
import works.windmill.core.AppBuild
import works.windmill.core.AppEvent
import works.windmill.core.AppleEnd
import works.windmill.core.AppleWish
import works.windmill.core.Device
import works.windmill.core.Heard
import works.windmill.system.BrowserWalk
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.Session
import works.windmill.system.SessionVault

class AppLifeTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // Takes whatever comes, an event at a time, and writes down where it went.
    private class Server : Network {
        val asked = mutableListOf<String>()

        // Until when the products' services say nothing.
        var saysNothing: Job? = null

        var isAccountThere = true

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            asked += request.path
            // The products' services are not there for a sign-in, and it is whole without them on a phone that holds nothing.
            if ("/v1/sync/" in request.path) {
                saysNothing?.join()
                return null
            }
            if (request.path == "/v1/me") {
                val me = """{"signInMethods":[{"kind":"email","email":"john@example.com"}]}"""
                return if (isAccountThere) ServiceAnswer(200, me.toByteArray()) else null
            }
            if (request.path == "/v1/auth/apple/browser") return ServiceAnswer(200, """{"attached":true}""".toByteArray())

            return if (request.path == "/v1/events") ServiceAnswer(202, """{"accepted":1}""".toByteArray()) else ServiceAnswer(204, ByteArray(0))
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    // The stores do not know where the account stands before the phone's key is there.
    private class SlowSeal : Seal {
        val isThere = CountDownLatch(1)

        @Volatile var isBroken = false
        val looks = AtomicInteger()

        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray): ByteArray {
            isThere.await(30, TimeUnit.SECONDS)
            looks.incrementAndGet()
            if (isBroken) throw GeneralSecurityException()
            return closed
        }
    }

    private class Told : Stores {
        val words = mutableListOf<String>()

        override fun start() {
            words += "start"
        }

        override fun hear(heard: Heard) {
            words += checkNotNull(heard::class.simpleName)
        }

        // How often they looked for an answer that nobody will finish.
        var looks = 0

        override fun endAbandonedTurns() {
            looks += 1
        }
    }

    private inner class App(scope: CoroutineScope) {
        val seal = SlowSeal()
        val server = Server()
        val stores = Told()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, seal) { if (!seal.isBroken) throw AssertionError(it.word) }
        private val build = AppBuild(version = "1.0.0", build = "1", release = "android-1.0.0-1", environment = "development")
        val events = EventKeeper(phone, server, vault, build, scope)
        val aiAnswers = AiAnswersKeeper(phone, phone.Lane(), server, vault, { }, scope)
        private val aiPasses = AiPasses(phone, phone.Lane(), server, vault, { }, scope)
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        private val doors = AccountDoors(server) { }
        val apple: AppleWalkKeeper =
            AppleWalkKeeper(phone, doors, vault, BrowserWalk { true }, account, { throw AssertionError("nobody signs in by Apple here") }, { }, { }, scope)
        val signIn =
            SignInKeeper(doors, account, UpdateKeeper(phone, NoTraining(), { }, scope), ArrivalKeeper(StoredArrival(phone), { }, scope), { }, scope, apple)
        private val journal = JournalKeeper(StoredJournal(phone), scope, onWords = { }) { 100 }
        private val echoes = EchoKeeper(phone, phone.Lane(), journal, aiAnswers, server, vault, { })
        val life = AppLife(stores, account, signIn, aiAnswers, aiPasses, echoes, events, scope)
    }

    // A session of somebody who has left, which its server is still to end.
    private suspend fun somebodyLeft() {
        val open = SlowSeal().apply { isThere.countDown() }
        val vault = SessionVault({ File(folder.root, "sessions") }, open) { throw AssertionError(it.word) }
        vault.keep(Session("John Doe", Credential("session of John Doe")))
        vault.end("John Doe")
    }

    private fun played(test: suspend (App) -> Unit) = runBlocking {
        somebodyLeft()
        test(App(this))
        coroutineContext.job.cancelChildren()
    }

    // Shorter than the time between two posts of a standing app, so that the next of those is not taken for what is awaited.
    private suspend fun until(isSo: () -> Boolean) = withTimeout(20_000) {
        while (!isSo()) delay(20)
    }

    @Test
    fun `the stores hear nothing until they know where the account stands, and then all of it in its order`() =
        played { app ->
            app.life.start()
            app.life.comeToFront()
            app.life.networkIsGone()
            app.life.networkIsBack()
            assertEquals(true, app.signIn.arrivals.isInFront)
            delay(500)
            assertEquals(0, app.stores.looks)
            app.life.goBehind()
            assertEquals(false, app.signIn.arrivals.isInFront)
            delay(500)
            assertEquals(emptyList<String>(), app.stores.words)

            app.seal.isThere.countDown()
            until { app.stores.words.size == 5 }
            assertEquals(listOf("start", "InFront", "NetworkGone", "NetworkBack", "Behind"), app.stores.words)
            assertEquals(0, app.stores.looks)

            // Only while the app is in front do they look for the answers that nobody will finish.
            app.life.comeToFront()
            assertEquals(true, app.signIn.arrivals.isInFront)
            until { app.stores.looks == 1 }
        }

    // The minutes are the test's own, so none is waited for.
    @Test
    fun `the answers that nobody will finish are looked for each minute in front, and never behind`() = runTest {
        val app = App(backgroundScope)
        app.seal.isThere.countDown()
        app.life.start()
        app.life.comeToFront()
        // The stores and the credentials take the phone's own time to open.
        val latest = System.nanoTime() + 20.seconds.inWholeNanoseconds
        while (app.stores.looks == 0 && System.nanoTime() < latest) {
            runCurrent()
            Thread.sleep(1)
        }
        assertEquals(1, app.stores.looks)

        advanceTimeBy(2.minutes)
        runCurrent()
        assertEquals(3, app.stores.looks)

        app.life.goBehind()
        advanceTimeBy(5.minutes)
        assertEquals(3, app.stores.looks)
    }

    // John Doe is signed in and went to Apple's page to add it, and the process died while he was there. The next one is given.
    private fun afterWalk(test: suspend (App) -> Unit) = runBlocking {
        val dying = App(this)
        dying.seal.isThere.countDown()
        dying.life.start()
        dying.account.untilSettled()
        dying.account.signIn(OpenedSession("John Doe", Credential("first-token"), name = "John", email = "john@example.com"))
        until { dying.account.whose is Whose.Persons && dying.account.progress == AccountProgress.Rests }
        dying.apple.press(AppleWish.ADD)
        until { dying.apple.stand == AppleStand.Away(null) }
        coroutineContext.job.cancelChildren()

        test(App(this))
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `a link from Apple's page that starts the app waits for the credentials and the account, and is then theirs`() = afterWalk { app ->
        app.life.start()
        app.apple.hear("https://windmill.works/signin/apple?code=${"a".repeat(43)}")
        delay(500)
        assertEquals(emptyList<String>(), app.server.asked)

        app.seal.isThere.countDown()
        until { app.apple.ended != null }
        assertEquals(AppleWalkEnd(AppleWish.ADD, AppleEnd.Added), app.apple.ended)
    }

    @Test
    fun `a walk that an earlier process left is taken up as the app starts, though no link comes`() = afterWalk { app ->
        app.seal.isThere.countDown()
        app.life.start()
        until { app.apple.wish == AppleWish.ADD }
        assertEquals(emptyList<String>(), app.server.asked)
    }

    @Test
    fun `a link that finds the credentials closed waits for the next time the app comes to the front`() = afterWalk { app ->
        app.seal.isBroken = true
        app.seal.isThere.countDown()
        app.life.start()
        app.apple.hear("https://windmill.works/signin/apple?code=${"a".repeat(43)}")
        until { app.account.progress != null }
        delay(500)
        assertEquals(0, app.server.asked.count { it == "/v1/auth/apple/browser" })

        app.seal.isBroken = false
        app.life.comeToFront()
        until { app.apple.ended != null }
        assertEquals(AppleWalkEnd(AppleWish.ADD, AppleEnd.Added), app.apple.ended)
    }

    @Test
    fun `whoever is signed in is named though the credentials do not open, and nobody is uncertain once they have`() = afterWalk { app ->
        app.seal.isBroken = true
        app.seal.isThere.countDown()
        app.life.start()
        until { app.account.progress != null }
        val john = Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false))
        assertEquals(john, app.account.whose)

        app.seal.isBroken = false
        app.life.comeToFront()
        app.account.untilSettled()
        assertEquals(john, app.account.whose)

        // Nothing is read again now, so nobody is uncertain for a moment.
        app.life.comeToFront()
        assertEquals(AccountProgress.Rests, app.account.progress)
    }

    @Test
    fun `where the credentials never open the rooms do, a sign-in says at once that it is not kept, and nobody looks without end`() = played { app ->
        app.seal.isBroken = true
        app.seal.isThere.countDown()
        app.life.start()
        repeat(3) {
            app.life.comeToFront()
            until { app.account.progress != null }
            delay(500)

            val looks = app.seal.looks.get()
            delay(1500)
            assertEquals(looks, app.seal.looks.get())
            app.life.goBehind()
        }

        until { app.stores.words.size == 7 }
        assertEquals(Whose.Phones, app.account.whose)
        assertEquals(listOf("start") + List(3) { listOf("InFront", "Behind") }.flatten(), app.stores.words)
        assertEquals(false, app.account.signIn(OpenedSession("John Doe", Credential("first-token"), name = "John", email = "john@example.com")))
    }

    @Test
    fun `it is not certain who is here while an account comes`() = runBlocking {
        val app = App(this)
        app.seal.isThere.countDown()
        app.life.start()
        app.account.untilSettled()
        assertEquals(null, app.account.account)

        val answers = Job()
        app.server.saysNothing = answers
        launch { app.account.signIn(OpenedSession("John Doe", Credential("first-token"), name = "John", email = "john@example.com")) }
        until { app.server.asked.any { it.endsWith("/v1/sync/hello") } }
        assertEquals(null, withTimeoutOrNull(300) { app.account.untilSettled() })

        answers.complete()
        app.account.untilSettled()
        assertEquals("John Doe", app.account.account)
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `an update that a service asked an earlier process for is known as the app starts`() = runBlocking {
        ServicesOnLoopback(listOf(folder.root)).close()
        val refusing = object : Network by Server() {
            override suspend fun send(request: ServiceRequest) = ServiceAnswer(426, """{"error":"upgrade-required"}""".toByteArray())
        }
        val earlier = phoneDevice(folder.root)
        val driver = Driver(earlier, refusing, { account -> Holding.Kept(Credential("session of $account")) }, { }, this)
        driver.start()
        driver.hear(Heard.InFront)
        val lane = earlier.Lane()
        withTimeout(20_000) { while (lane.ask(Device::needsUpdate).needsUpdate != true) delay(20) }
        coroutineContext.job.cancelChildren()

        val app = App(this)
        app.seal.isThere.countDown()
        app.life.start()
        until { app.signIn.update.isNeeded }
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `a session that is owed is ended as the app comes to the front`() = played { app ->
        app.seal.isThere.countDown()
        app.life.start()
        delay(500)
        assertEquals(emptyList<String>(), app.server.asked)

        app.life.comeToFront()
        until { "/v1/auth/logout" in app.server.asked }
    }

    @Test
    fun `a session that is owed is ended as the network comes back, and the sign-in knows of both`() = played { app ->
        app.seal.isThere.countDown()
        app.life.start()
        app.life.networkIsGone()
        assertEquals(true, app.signIn.isOffline)
        delay(500)
        assertEquals(emptyList<String>(), app.server.asked)

        app.life.networkIsBack()
        assertEquals(false, app.signIn.isOffline)
        until { "/v1/auth/logout" in app.server.asked }
    }

    @Test
    fun `the answers about AI services are read as the network comes back, once it is known who is there`() = played { app ->
        app.life.networkIsBack()
        delay(500)
        assertEquals(null, app.aiAnswers.answers)

        app.seal.isThere.countDown()
        app.life.start()
        until { app.aiAnswers.answers != null }
    }

    @Test
    fun `what happened goes as the app comes to the front, and once more as it leaves`() = played { app ->
        app.seal.isThere.countDown()
        app.life.start()
        fun posts() = app.server.asked.count { it == "/v1/events" }

        app.events.tell(AppEvent.AuthCodeRequested)
        delay(500)
        assertEquals(0, posts())
        app.life.comeToFront()
        until { posts() == 1 }

        // The round that posted it looks for more before it ends, and would take along what is told until then.
        app.events.post()
        app.events.tell(AppEvent.AuthCodeRequested)
        delay(500)
        assertEquals(1, posts())
        app.life.goBehind()
        until { posts() == 2 }
    }

    @Test
    fun `an account whose deletion no answer came to is looked for as the network comes back`() = played { app ->
        app.seal.isThere.countDown()
        app.life.start()
        app.life.untilKnown()
        app.account.signIn(OpenedSession("John Doe", Credential("first-token"), name = "John", email = "john@example.com"))
        until { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }

        app.server.isAccountThere = false
        app.account.delete("John Doe")
        until { app.account.progress is AccountProgress.NotClosed }
        app.server.isAccountThere = true
        app.life.networkIsBack()
        until { app.account.progress == AccountProgress.Rests }
        assertEquals(2, app.server.asked.count { it == "/v1/me" })
        assertEquals(true, app.account.whose is Whose.Persons)
    }
}
