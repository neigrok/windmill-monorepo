package works.windmill.app.ai

import java.io.File
import java.security.GeneralSecurityException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.phoneDevice
import works.windmill.core.AccountProgress
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.PassUse
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

class AiPassesTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // The doors of the backend that let a phone to the AI service. Each says who asked: a session, an installation, both or neither.
    private class Server : Network {
        val asked = mutableListOf<String>()
        val refusals = mutableMapOf<String, Pair<Int, String>>()
        var before: suspend () -> Unit = { }

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (!request.path.startsWith("/v1/ai/")) return null

            val door = request.path.substringAfterLast('/')
            val installation = request.headers["X-Windmill-Installation"]?.take(3)
            asked += listOfNotNull(door, request.credential?.token, installation).joinToString(" ")
            val count = asked.count { it.startsWith(door) }
            before()

            refusals[door]?.let { (status, code) -> return answer(status, """{"error":"No.","code":"$code"}""") }
            return when (door) {
                "installations" -> answer(201, """{"allowance":null,"bound":false,"credential":"${"$count".repeat(43)}"}""")
                "passes" -> answer(200, """{"expiresIn":600000,"pass":"pass-$count"}""")
                else -> answer(200, """{"allowance":null,"bound":true}""")
            }
        }

        private fun answer(status: Int, body: String) = ServiceAnswer(status, body.toByteArray())

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private class Reach(var isInReach: Boolean = true) : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = if (isInReach) closed else throw GeneralSecurityException("out of reach")
    }

    private inner class App(root: File, server: Network, private val scope: CoroutineScope, seal: Seal = Reach()) {
        private val phone = phoneDevice(root)
        val file = File(root, "sessions")
        private val vault = SessionVault({ file }, seal) { }
        val told = mutableListOf<AppEvent>()
        val passes = AiPasses(phone, phone.Lane(), server, vault, told::add, scope)
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), { }, passes::settle, scope)

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(OpenedSession(name, Credential(name), name = "", email = "john@example.com")))
            settles()
            assertEquals(AccountProgress.Rests, account.progress)
        }

        suspend fun settles() {
            val own = scope.coroutineContext.job.children.toList()
            own.forEach { it.join() }
            if (own.isNotEmpty()) settles()
        }
    }

    private val signedOut = PassUse(account = null, "gym-coach", 1uL)
    private val john = PassUse("John Doe", "gym-coach", 1uL)

    private fun said(passed: Passed) = when (passed) {
        is Passed.Ready -> passed.pass.token()
        is Passed.Refused -> passed.code
        Passed.Lost -> "lost"
    }

    @Test
    fun `two first questions of somebody signed out share one installation and one pass`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)

        val passed = List(2) { async { said(app.passes.pass(signedOut, expired = null)) } }.awaitAll()
        assertEquals(listOf("pass-1", "pass-1"), passed)
        assertEquals(listOf("installations", "passes 111"), server.asked)

        val next = App(folder.root, server, this)
        assertEquals("pass-2", said(next.passes.pass(signedOut, expired = null)))
        assertEquals("passes 111", server.asked.last())
        assertEquals(3, server.asked.size)
        assertEquals(emptyList<AppEvent>(), app.told + next.told)
    }

    @Test
    fun `two questions whose pass has expired share one renewal`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        val first = (app.passes.pass(john, expired = null) as Passed.Ready).pass.number()

        val renewed = List(2) { async { said(app.passes.pass(john, expired = first)) } }.awaitAll()
        assertEquals(listOf("pass-2", "pass-2"), renewed)
        assertEquals(listOf("passes John Doe", "passes John Doe"), server.asked)
    }

    @Test
    fun `no pass outlives a sign-in, which may change what it says of its person`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this).apply { signsIn("John Doe") }
        assertEquals("pass-1", said(app.passes.pass(john, expired = null)))

        app.signsIn("John Doe")
        assertEquals("pass-2", said(app.passes.pass(john, expired = null)))
    }

    @Test
    fun `whoever leaves while the installation is on its way leaves it to the next question`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        val isAsked = CompletableDeferred<Unit>()
        val mayAnswer = CompletableDeferred<Unit>()
        server.before = {
            isAsked.complete(Unit)
            mayAnswer.await()
        }

        val leaves = launch { app.passes.pass(signedOut, expired = null) }
        isAsked.await()
        leaves.cancelAndJoin()
        mayAnswer.complete(Unit)
        assertEquals("pass-1", said(app.passes.pass(signedOut, expired = null)))
        assertEquals(listOf("installations", "passes 111"), server.asked)
    }

    @Test
    fun `an installation that could not be written is used once it is, and no other is asked for`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        val inTheWay = File(app.file.path + ".next").apply { mkdir() }
        assertEquals("invalid-answer", said(app.passes.pass(signedOut, expired = null)))
        assertEquals("invalid-answer", said(app.passes.pass(signedOut, expired = null)))

        inTheWay.delete()
        assertEquals("pass-1", said(app.passes.pass(signedOut, expired = null)))
        assertEquals(listOf("installations", "passes 111"), server.asked)
    }

    @Test
    fun `credentials that cannot be read ask for nothing`() = runBlocking {
        val server = Server()
        App(folder.root, server, this).passes.pass(signedOut, expired = null)
        server.asked.clear()

        val app = App(folder.root, server, this, Reach(isInReach = false))
        assertEquals("invalid-answer", said(app.passes.pass(signedOut, expired = null)))
        assertEquals("invalid-answer", said(app.passes.pass(john, expired = null)))
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test
    fun `an account whose session is gone asks for nothing`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)

        assertEquals("unauthenticated", said(app.passes.pass(john, expired = null)))
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test
    fun `an installation that the backend knows no more is kept, and none is asked for in its place`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        server.refusals["passes"] = 401 to "invalid_installation"

        repeat(2) { assertEquals("invalid_installation", said(app.passes.pass(signedOut, expired = null))) }
        assertEquals(listOf("installations", "passes 111", "passes 111"), server.asked)
        val failed = app.told.filterIsInstance<AppEvent.ApiRequestFailed>().map { Triple(it.operation, it.failure, it.status) }
        assertEquals(List(2) { Triple(ApiOperation.REQUEST_PASS, ApiFailure.HTTP, 401.toUShort()) }, failed)
    }

    @Test
    fun `where AI is switched off for whoever is signed out the door is asked once`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        server.refusals["installations"] = 503 to "anonymous_ai_unavailable"

        repeat(2) { assertEquals("anonymous_ai_unavailable", said(app.passes.pass(signedOut, expired = null))) }
        assertEquals(listOf("installations"), server.asked)
    }

    @Test
    fun `whoever signs in is told of to the backend with the installation, once it has listened`() = runBlocking {
        val server = Server()
        val app = App(folder.root, server, this)
        app.passes.pass(signedOut, expired = null)
        server.asked.clear()

        server.refusals["bind"] = 503 to "ai_accounting_unavailable"
        app.signsIn("John Doe")
        assertEquals(listOf("bind John Doe 111"), server.asked)

        server.refusals.clear()
        repeat(2) {
            app.passes.settle()
            app.settles()
        }
        assertEquals(List(2) { "bind John Doe 111" }, server.asked)

        assertEquals("pass-1", said(app.passes.pass(john, expired = null)))
        assertEquals("passes John Doe 111", server.asked.last())
    }

    @Test
    fun `a phone that never asked signed out tells the backend nothing at a sign-in`() = runBlocking {
        val server = Server()
        App(folder.root, server, this).signsIn("John Doe")

        assertEquals(emptyList<String>(), server.asked)
    }
}
