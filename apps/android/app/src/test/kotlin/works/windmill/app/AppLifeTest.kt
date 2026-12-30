package works.windmill.app

import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiPasses
import works.windmill.app.events.EventKeeper
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AppBuild
import works.windmill.core.AppEvent
import works.windmill.core.Device
import works.windmill.core.Heard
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

        override suspend fun send(request: ServiceRequest): ServiceAnswer {
            asked += request.path
            return if (request.path == "/v1/events") ServiceAnswer(202, """{"accepted":1}""".toByteArray()) else ServiceAnswer(204, ByteArray(0))
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    // The stores do not know where the account stands before the phone's key is there.
    private class SlowSeal : Seal {
        val isThere = CountDownLatch(1)

        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray): ByteArray {
            isThere.await(30, TimeUnit.SECONDS)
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
    }

    private inner class App(scope: CoroutineScope) {
        val seal = SlowSeal()
        val server = Server()
        val stores = Told()
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, seal) { throw AssertionError(it.word) }
        private val build = AppBuild(version = "1.0.0", build = "1", release = "android-1.0.0-1", environment = "development")
        val events = EventKeeper(phone, server, vault, build, scope)
        val aiAnswers = AiAnswersKeeper(phone, phone.Lane(), server, vault, { }, scope)
        private val aiPasses = AiPasses(phone, phone.Lane(), server, vault, { }, scope)
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        val signIn = SignInKeeper(AccountDoors(server) { }, account, UpdateKeeper(phone, NoTraining(), { }, scope), ArrivalKeeper(StoredArrival(phone), { }, scope), { }, scope)
        val life = AppLife(stores, account, signIn, aiAnswers, aiPasses, events, scope)
    }

    // A session of somebody who has left, which its server is still to end.
    private suspend fun somebodyLeft() {
        val open = SlowSeal().apply { isThere.countDown() }
        val vault = SessionVault({ File(folder.root, "sessions") }, open) { throw AssertionError(it.word) }
        vault.keep(Session("John Doe", Credential("session of John Doe"), name = "John", email = "john@example.com"))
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
            app.life.goBehind()
            assertEquals(false, app.signIn.arrivals.isInFront)
            delay(500)
            assertEquals(emptyList<String>(), app.stores.words)

            app.seal.isThere.countDown()
            until { app.stores.words.size == 5 }
            assertEquals(listOf("start", "InFront", "NetworkGone", "NetworkBack", "Behind"), app.stores.words)

            app.life.comeToFront()
            assertEquals(true, app.signIn.arrivals.isInFront)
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

        // The post is still to hear its answer and to look for more, and would take the next event along.
        delay(500)
        app.events.tell(AppEvent.AuthCodeRequested)
        delay(500)
        assertEquals(1, posts())
        app.life.goBehind()
        until { posts() == 2 }
    }
}
